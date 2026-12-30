//! Issue 64: the weekly backup health report. Backer otherwise speaks up only when something is wrong, so silence
//! looks the same as broken. Once a week (Sunday 10 AM local, on by default, can be turned off) it posts one
//! notification such as "All 4 jobs protected. 182,410 files. Last checked Sunday. Nothing skipped." The same
//! report is a card in the app, a line in the tray menu, and the MCP tool `backup_health` ("am I backed up?").
//! Problems still alert straight away as before; this is the regular good news, and the place where a job that has
//! quietly fallen behind shows up.
use crate::{es, now_ts, Agent};
use backer_core::*;
use jiff::{tz::TimeZone, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;

const DAY: i64 = 86_400;
/// A scheduled job with no successful backup for this long is not counted as protected (unless its own
/// missed-backup alert says otherwise). Jobs run by hand get longer.
pub const STALE_SCHEDULED_DAYS: i64 = 7;
pub const STALE_MANUAL_DAYS: i64 = 30;

/// When the report goes out: Sundays at 10 AM, after the Sunday-night check has had time to finish.
pub fn report_slot() -> Schedule {
    Schedule::Weekly { days: vec![7], hour: 10, minute: 0 }
}

/// What the report knows about one job.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobFacts {
    pub id: JobId,
    pub name: String,
    pub paused: bool,
    pub manual: bool,
    pub alert_after_days: Option<u32>,
    pub files: u64,
    pub last_success: Option<i64>,
    /// Status of the newest finished run (not running or cancelled).
    pub last_status: Option<RunStatus>,
    /// Files skipped or not readable in that run.
    pub skipped: u64,
    /// When the NAS copies were last checked and found intact.
    pub last_checked_ok: Option<i64>,
    /// The newest check found damaged or missing copies.
    pub check_problems: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobHealth {
    pub id: JobId,
    pub name: String,
    pub protected: bool,
    pub files: u64,
    pub last_success: Option<i64>,
    pub skipped: u64,
    /// Why it is not protected, in a sentence.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    pub at: i64,
    pub jobs_total: usize,
    pub jobs_protected: usize,
    pub files: u64,
    pub last_checked: Option<i64>,
    pub skipped: u64,
    /// "All 4 jobs protected. 182,410 files. Last checked Sunday. Nothing skipped."
    pub headline: String,
    /// One sentence per job that needs attention.
    pub attention: Vec<String>,
    /// Short form for the tray menu: "Protected, checked 2 days ago".
    pub menu_line: String,
    pub jobs: Vec<JobHealth>,
}

impl HealthReport {
    pub fn all_protected(&self) -> bool {
        self.jobs_total > 0 && self.jobs_protected == self.jobs_total
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", fmt_n(n), if n == 1 { one } else { many })
}

/// 182410 -> "182,410".
pub fn fmt_n(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "today", "yesterday", "Sunday" (within the last week) or "Nov 3", in local time.
pub fn day_word(t: i64, now: i64, tz: &TimeZone) -> String {
    let (Ok(a), Ok(b)) = (Timestamp::from_second(t), Timestamp::from_second(now)) else { return "recently".into() };
    let (a, b) = (a.to_zoned(tz.clone()).date(), b.to_zoned(tz.clone()).date());
    let days = (b - a).get_days();
    match days {
        d if d <= 0 => "today".into(),
        1 => "yesterday".into(),
        d if d < 7 => a.strftime("%A").to_string(),
        _ => a.strftime("%b %-d").to_string(),
    }
}

fn job_health(f: &JobFacts, now: i64) -> JobHealth {
    let stale_days = f.alert_after_days.filter(|d| *d > 0).map(i64::from).unwrap_or(if f.manual { STALE_MANUAL_DAYS } else { STALE_SCHEDULED_DAYS });
    let name = &f.name;
    let problem = if f.paused {
        Some(format!("{name} is paused."))
    } else if f.last_success.is_none() {
        Some(format!("{name} has not finished a backup yet."))
    } else if f.last_status == Some(RunStatus::Failed) {
        Some(format!("{name}: the last backup did not finish."))
    } else if f.check_problems {
        Some(format!("{name}: the last check found copies on the NAS with a problem."))
    } else {
        f.last_success.filter(|t| now - t >= stale_days * DAY).map(|t| format!("{name} has not backed up in {} days.", (now - t) / DAY))
    };
    JobHealth { id: f.id, name: f.name.clone(), protected: problem.is_none(), files: f.files, last_success: f.last_success, skipped: f.skipped, problem }
}

/// Builds the report from what is known about each job. Pure, so it is tested without an agent.
pub fn summarize(facts: &[JobFacts], now: i64, tz: &TimeZone) -> HealthReport {
    let jobs: Vec<JobHealth> = facts.iter().map(|f| job_health(f, now)).collect();
    let protected = jobs.iter().filter(|j| j.protected).count();
    let files: u64 = jobs.iter().map(|j| j.files).sum();
    let skipped: u64 = jobs.iter().map(|j| j.skipped).sum();
    let last_checked = facts.iter().filter_map(|f| f.last_checked_ok).max();
    let attention: Vec<String> = jobs.iter().filter_map(|j| j.problem.clone()).collect();
    let total = jobs.len();
    let (headline, menu_line) = if total == 0 {
        ("No backup jobs yet.".to_string(), "No backup jobs yet".to_string())
    } else {
        let lead = match (protected, total) {
            (1, 1) => "Your backup job is protected.".to_string(),
            (p, t) if p == t => format!("All {t} jobs protected."),
            (p, t) => format!("{p} of {t} jobs protected."),
        };
        let checked = match last_checked {
            Some(t) => format!("Last checked {}.", day_word(t, now, tz)),
            None => "Not checked yet.".to_string(),
        };
        let skip = if skipped == 0 { "Nothing skipped.".to_string() } else { format!("{} skipped.", plural(skipped, "file", "files")) };
        let headline = format!("{lead} {}. {checked} {skip}", plural(files, "file", "files"));
        let menu = if protected == total {
            match last_checked {
                Some(t) => format!("Protected, checked {}", ago(t, now)),
                None => "Protected".to_string(),
            }
        } else {
            let n = total - protected;
            format!("{} need{} attention", plural(n as u64, "job", "jobs"), if n == 1 { "s" } else { "" })
        };
        (headline, menu)
    };
    HealthReport { at: now, jobs_total: total, jobs_protected: protected, files, last_checked, skipped, headline, attention, menu_line, jobs }
}

/// "today", "yesterday", "3 days ago", "2 weeks ago".
fn ago(t: i64, now: i64) -> String {
    match (now - t) / DAY {
        d if d <= 0 => "today".into(),
        1 => "yesterday".into(),
        d if d < 14 => format!("{d} days ago"),
        d => format!("{} weeks ago", d / 7),
    }
}

/// The weekly notification.
pub fn notice(r: &HealthReport) -> (String, String) {
    if r.all_protected() {
        ("Weekly backup report".into(), r.headline.clone())
    } else {
        let n = r.jobs_total - r.jobs_protected;
        let first = r.attention.first().cloned().unwrap_or_default();
        (format!("Weekly backup report: {} need{} attention", plural(n as u64, "job", "jobs"), if n == 1 { "s" } else { "" }), format!("{} {first}", r.headline))
    }
}

/// Kept beside the database, like the state-backup settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// Send the weekly notification. On unless the person turns it off.
    pub enabled: bool,
    /// When the last weekly report was made (sent, or due while turned off).
    pub last_at: Option<i64>,
    pub last: Option<HealthReport>,
}

impl Default for Saved {
    fn default() -> Self {
        Self { enabled: true, last_at: None, last: None }
    }
}

impl Agent {
    fn health_file(&self) -> PathBuf {
        self.db_path.with_file_name("health-report.json")
    }

    fn health_saved(&self) -> Saved {
        std::fs::read(self.health_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save_health(&self, s: &Saved) -> std::result::Result<(), String> {
        let tmp = self.health_file().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.health_file()).map_err(|e| e.to_string())
    }

    /// The report as things stand right now.
    pub fn health_report(&self, now: i64) -> Result<HealthReport> {
        let store = self.store()?;
        let mut facts = vec![];
        for job in store.list_jobs()? {
            let last = store.list_runs(job.id, 10)?.into_iter().find(|r| !matches!(r.status, RunStatus::Running | RunStatus::Cancelled));
            let checks = store.list_verifications(job.id, 10)?;
            let newest = checks.iter().find(|v| !matches!(v.status, VerifyStatus::Running | VerifyStatus::Cancelled));
            facts.push(JobFacts {
                id: job.id,
                name: job.name.clone(),
                paused: job.paused,
                manual: job.schedule == Schedule::Manual,
                alert_after_days: job.alert_after_days,
                files: store.count_files(job.id)?,
                last_success: store.last_success(job.id)?,
                last_status: last.as_ref().map(|r| r.status),
                skipped: last.as_ref().map(|r| r.stats.skipped + r.stats.warnings).unwrap_or(0),
                last_checked_ok: checks.iter().filter(|v| v.status == VerifyStatus::Ok).filter_map(|v| v.finished.or(Some(v.started))).max(),
                check_problems: newest.is_some_and(|v| v.status == VerifyStatus::Problems),
            });
        }
        Ok(summarize(&facts, now, &self.tz))
    }

    /// For the app: the report now, the last weekly one, and whether the weekly notification is on.
    pub fn health_json(&self, now: i64) -> std::result::Result<Value, String> {
        let s = self.health_saved();
        let next = backer_sched::next_run(&report_slot(), s.last_at.and_then(|t| Timestamp::from_second(t).ok()), now_ts(), &self.tz).map(|t| t.as_second());
        Ok(json!({"now": self.health_report(now).map_err(es)?, "last": s.last, "enabled": s.enabled, "next": next}))
    }

    pub fn set_health_report_enabled(&self, on: bool, now: i64) -> std::result::Result<Value, String> {
        let mut s = self.health_saved();
        s.enabled = on;
        self.save_health(&s)?;
        self.health_json(now)
    }

    /// Makes the weekly report when its slot comes round (a slot missed while the computer was off is made up once).
    /// The first slot after install is the first report. Returns the report when one was made.
    pub fn health_tick(&self, now: Timestamp) -> Option<HealthReport> {
        let mut s = self.health_saved();
        let slot = Job { schedule: report_slot(), catch_up: true, ..empty_job() };
        // No history yet: start counting from now, so a new install does not report at once.
        let Some(last) = s.last_at else {
            s.last_at = Some(now.as_second());
            let _ = self.save_health(&s);
            return None;
        };
        if !backer_sched::is_due(&slot, Timestamp::from_second(last).ok(), now, &self.tz) {
            return None;
        }
        let report = self.health_report(now.as_second()).ok()?;
        s.last_at = Some(now.as_second());
        s.last = Some(report.clone());
        let _ = self.save_health(&s);
        if s.enabled && report.jobs_total > 0 {
            let (title, body) = notice(&report);
            self.notifier.notify(&title, &body);
        }
        Some(report)
    }
}

fn empty_job() -> Job {
    Job { id: 0, name: String::new(), folders: vec![], dest_root: String::new(), schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_797_000_000; // Friday 2026-12-11, 14:40 UTC

    fn good(id: JobId, name: &str, files: u64) -> JobFacts {
        JobFacts { id, name: name.into(), files, last_success: Some(NOW - DAY), last_status: Some(RunStatus::Ok), last_checked_ok: Some(NOW - 3 * DAY), ..Default::default() }
    }

    #[test]
    fn all_protected_reads_like_the_issue() {
        let facts = [good(1, "Docs", 100_000), good(2, "Photos", 80_000), good(3, "Music", 2_000), good(4, "Mail", 410)];
        let r = summarize(&facts, NOW, &TimeZone::UTC);
        let checked = day_word(NOW - 3 * DAY, NOW, &TimeZone::UTC);
        assert_eq!(r.headline, format!("All 4 jobs protected. 182,410 files. Last checked {checked}. Nothing skipped."));
        assert!(r.all_protected());
        assert_eq!(r.menu_line, "Protected, checked 3 days ago");
        assert_eq!(notice(&r).0, "Weekly backup report");
    }

    #[test]
    fn jobs_that_fell_behind_are_named() {
        let mut stale = good(2, "Photos", 10);
        stale.last_success = Some(NOW - 9 * DAY);
        let mut paused = good(3, "Music", 10);
        paused.paused = true;
        let mut failed = good(4, "Mail", 10);
        failed.last_status = Some(RunStatus::Failed);
        let mut damaged = good(5, "Work", 10);
        damaged.check_problems = true;
        let never = JobFacts { id: 6, name: "New".into(), ..Default::default() };
        let mut skipping = good(7, "Code", 10);
        skipping.skipped = 12;
        let r = summarize(&[good(1, "Docs", 10), stale, paused, failed, damaged, never, skipping], NOW, &TimeZone::UTC);
        assert_eq!((r.jobs_protected, r.jobs_total), (2, 7));
        assert!(r.headline.starts_with("2 of 7 jobs protected. 60 files."), "{}", r.headline);
        assert!(r.headline.ends_with("12 files skipped."), "{}", r.headline);
        assert_eq!(r.attention, [
            "Photos has not backed up in 9 days.",
            "Music is paused.",
            "Mail: the last backup did not finish.",
            "Work: the last check found copies on the NAS with a problem.",
            "New has not finished a backup yet.",
        ]);
        assert_eq!(r.menu_line, "5 jobs need attention");
        let (t, b) = notice(&r);
        assert_eq!(t, "Weekly backup report: 5 jobs need attention");
        assert!(b.ends_with("Photos has not backed up in 9 days."), "{b}");
    }

    #[test]
    fn staleness_follows_the_jobs_own_alert_and_manual_jobs_get_longer() {
        let mut manual = good(1, "Archive", 1);
        manual.manual = true;
        manual.last_success = Some(NOW - 20 * DAY);
        assert!(job_health(&manual, NOW).protected);
        manual.last_success = Some(NOW - 31 * DAY);
        assert!(!job_health(&manual, NOW).protected);
        let mut strict = good(2, "Docs", 1);
        strict.alert_after_days = Some(2);
        strict.last_success = Some(NOW - 3 * DAY);
        assert!(!job_health(&strict, NOW).protected);
    }

    #[test]
    fn one_job_no_jobs_and_never_checked() {
        let mut one = good(1, "Docs", 1);
        one.last_checked_ok = None;
        let r = summarize(&[one], NOW, &TimeZone::UTC);
        assert_eq!(r.headline, "Your backup job is protected. 1 file. Not checked yet. Nothing skipped.");
        assert_eq!(r.menu_line, "Protected");
        let none = summarize(&[], NOW, &TimeZone::UTC);
        assert_eq!((none.headline.as_str(), none.all_protected()), ("No backup jobs yet.", false));
    }

    #[test]
    fn days_are_named_the_way_people_say_them() {
        let tz = TimeZone::UTC;
        assert_eq!(day_word(NOW, NOW, &tz), "today");
        assert_eq!(day_word(NOW - DAY, NOW, &tz), "yesterday");
        assert_eq!(day_word(NOW - 3 * DAY, NOW, &tz), "Tuesday");
        assert_eq!(day_word(NOW - 6 * DAY, NOW, &tz), "Saturday");
        assert_eq!(day_word(NOW - 20 * DAY, NOW, &tz), "Nov 21");
        assert_eq!(fmt_n(182_410), "182,410");
        assert_eq!(fmt_n(999), "999");
        assert_eq!(fmt_n(1_000_000), "1,000,000");
    }
}
