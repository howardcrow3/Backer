//! Shared types. No I/O, no dependencies on other backer crates.
use serde::{Deserialize, Serialize};

pub mod exclude;
pub use exclude::ExcludeSet;

pub type JobId = i64;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("store: {0}")]
    Store(String),
    #[error("connector: {0}")]
    Connector(String),
    #[error("destination not ready: {0}")]
    DestinationNotReady(String),
    /// The NAS refused the user name, password or key. Never retried (spec 8.2), so a NAS that
    /// blocks an address after repeated bad logins is not triggered.
    #[error("credentials rejected: {0}")]
    Credentials(String),
    /// The SFTP server's host key is not the one pinned on first connect. Blocks runs until the user approves it.
    #[error("host key changed: {0}")]
    HostKey(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("cancelled")]
    Cancelled,
}
pub type Result<T> = std::result::Result<T, Error>;

/// One source folder paired with its folder on the NAS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPair {
    /// Absolute path on this machine.
    pub source: String,
    /// Path relative to the destination root, e.g. "mac/Documents".
    pub dest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Only when the user clicks Run now.
    Manual,
    /// Every N minutes (5 to 1440), measured from the last run's start.
    EveryMinutes { minutes: u32 },
    EveryHours { hours: u32 },
    /// Local wall-clock time, every day.
    Daily { hour: u8, minute: u8 },
    /// Local wall-clock time on the given weekdays (1 = Monday .. 7 = Sunday).
    Weekly { days: Vec<u8>, hour: u8, minute: u8 },
    /// Local wall-clock time on one day of each month (1..=31). In shorter months it runs on the last day.
    Monthly { day: u8, hour: u8, minute: u8 },
    /// Whenever files in the source folders change: the agent watches them and backs up once they have been
    /// quiet for `quiet_secs` (30 to 3600). A full backup also runs when watching cannot be trusted (see backer-agent's `watch`).
    OnChange { quiet_secs: u32 },
}

impl Schedule {
    pub const MIN_EVERY_MINUTES: u32 = 5;
    pub const MAX_EVERY_MINUTES: u32 = 1440;
    pub const MIN_QUIET_SECS: u32 = 30;
    pub const MAX_QUIET_SECS: u32 = 3600;

    /// How often a job's NAS copies are checked until the user picks something else: every Sunday at 3 AM local time.
    /// Same slot as the app's "Every week" choice, so it shows as that option and not as "Custom".
    pub fn default_verify() -> Schedule {
        Schedule::Weekly { days: vec![7], hour: 3, minute: 0 }
    }

    /// How often a sample of files is restored to prove the way back works (issue 63), until the user picks something
    /// else: the 1st of each month at 4 AM local time, an hour after a check that falls on the same day.
    pub fn default_restore_test() -> Schedule {
        Schedule::Monthly { day: 1, hour: 4, minute: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub name: String,
    pub folders: Vec<FolderPair>,
    /// Root of the NAS destination: a mounted path (e.g. /Volumes/backups) or a connection URL
    /// (sftp://user@nas/volume1/backups, smb://user@nas/share/folder, nfs://nas/volume1/backups).
    /// Passwords and keys are never part of it; they live in the OS credential store.
    pub dest_root: String,
    pub schedule: Schedule,
    pub paused: bool,
    pub catch_up: bool,
    /// Exclude patterns such as `*.tmp` or `node_modules/` (see [`exclude`]). The field keeps its old name so
    /// saved jobs load unchanged; an exact name is a valid pattern.
    #[serde(default)]
    pub exclude_names: Vec<String>,
    /// Files larger than this are skipped with a warning. None = no limit.
    pub max_file_bytes: Option<u64>,
    /// Alert when this job has gone this many days without a successful backup. None = no alert.
    #[serde(default)]
    pub alert_after_days: Option<u32>,
}

impl Job {
    /// Refuses a job that would share NAS folders with another job on the same destination. Two jobs writing
    /// into one folder overwrite each other's copies, and removing a file one of them flagged as deleted would
    /// remove the other job's copy of the same name.
    pub fn check_no_shared_folders<'a>(&self, others: impl IntoIterator<Item = &'a Job>) -> Result<()> {
        for other in others {
            if other.id == self.id || other.dest_root.trim_end_matches(['/', '\\']) != self.dest_root.trim_end_matches(['/', '\\']) {
                continue;
            }
            for a in &self.folders {
                if let Some(b) = other.folders.iter().find(|b| dests_overlap(&a.dest, &b.dest)) {
                    return Err(Error::Invalid(format!(
                        "the NAS folder {} is already used by the job \"{}\" ({}). Choose a different subfolder on the NAS for this job.",
                        a.dest, other.name, b.dest
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.name.trim().is_empty() {
            return Err(Error::Invalid("name is empty".into()));
        }
        if self.folders.is_empty() {
            return Err(Error::Invalid("no folders".into()));
        }
        for f in &self.folders {
            if !std::path::Path::new(&f.source).is_absolute() {
                return Err(Error::Invalid(format!("source must be absolute: {}", f.source)));
            }
            if f.dest.starts_with('/') || f.dest.contains('\\') || f.dest.split('/').any(|p| p == "..") || f.dest.is_empty() {
                return Err(Error::Invalid(format!("bad destination: {}", f.dest)));
            }
        }
        // Two sources must not share a destination.
        for (i, a) in self.folders.iter().enumerate() {
            for b in &self.folders[i + 1..] {
                if a.dest == b.dest || a.dest.starts_with(&format!("{}/", b.dest)) || b.dest.starts_with(&format!("{}/", a.dest)) {
                    return Err(Error::Invalid(format!("destinations overlap: {} and {}", a.dest, b.dest)));
                }
            }
        }
        if let Schedule::Daily { hour, minute } | Schedule::Weekly { hour, minute, .. } | Schedule::Monthly { hour, minute, .. } = &self.schedule {
            if *hour > 23 || *minute > 59 {
                return Err(Error::Invalid("bad time".into()));
            }
        }
        match &self.schedule {
            Schedule::EveryMinutes { minutes } if !(Schedule::MIN_EVERY_MINUTES..=Schedule::MAX_EVERY_MINUTES).contains(minutes) => {
                return Err(Error::Invalid(format!("minutes must be {}-{}", Schedule::MIN_EVERY_MINUTES, Schedule::MAX_EVERY_MINUTES)));
            }
            Schedule::Monthly { day, .. } if !(1..=31).contains(day) => {
                return Err(Error::Invalid("day must be 1-31".into()));
            }
            Schedule::OnChange { quiet_secs } if !(Schedule::MIN_QUIET_SECS..=Schedule::MAX_QUIET_SECS).contains(quiet_secs) => {
                return Err(Error::Invalid(format!("wait must be {}-{} seconds", Schedule::MIN_QUIET_SECS, Schedule::MAX_QUIET_SECS)));
            }
            _ => {}
        }
        ExcludeSet::new(&self.exclude_names)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Ok,
    Warnings,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::Ok => "ok",
            RunStatus::Warnings => "warnings",
            RunStatus::Failed => "failed",
            RunStatus::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "running" => RunStatus::Running,
            "ok" => RunStatus::Ok,
            "warnings" => RunStatus::Warnings,
            "failed" => RunStatus::Failed,
            "cancelled" => RunStatus::Cancelled,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStats {
    /// Files looked at (excludes folders, excluded names and unreadable folders).
    pub scanned: u64,
    /// Files copied to the NAS (`new_files` + `updated`).
    pub copied: u64,
    pub bytes: u64,
    pub unchanged: u64,
    pub skipped: u64,
    /// Files or folders Backer could not read or copy. The rest of the run carries on.
    pub warnings: u64,
    pub newly_deleted: u64,
    /// Files copied that were not on the NAS before.
    #[serde(default)]
    pub new_files: u64,
    /// Files copied that replaced an older NAS copy.
    #[serde(default)]
    pub updated: u64,
    /// Names or folders skipped by the built-in and user exclude lists.
    #[serde(default)]
    pub excluded: u64,
    /// Problems that stopped the run or a whole source folder (destination not ready, source missing).
    #[serde(default)]
    pub errors: u64,
    #[serde(default)]
    pub duration_ms: u64,
    /// "manual" or "schedule"; empty for runs recorded before this was tracked.
    #[serde(default)]
    pub trigger: String,
}

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Manual,
    Schedule,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Manual => "manual",
            Trigger::Schedule => "schedule",
        }
    }
}

/// One row of a run's file log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRow {
    pub seq: u64,
    /// Seconds since the epoch. 0 for rows written before timestamps were recorded.
    pub ts: i64,
    /// new, updated, skipped, warning, error, deleted_flagged, or run (a run-level event). Older runs also have "copied".
    pub kind: String,
    pub path: String,
    pub detail: Option<String>,
    pub size: Option<u64>,
}

/// Which rows of a run's log to return.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogQuery {
    /// Only this kind. "attention" means warning, error and skipped together.
    pub kind: Option<String>,
    /// Case-insensitive text the path must contain.
    pub search: Option<String>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogPage {
    /// Rows matching the filter, across all pages.
    pub total: u64,
    pub rows: Vec<LogRow>,
}

/// What happened in one source folder during a run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderStat {
    pub source: String,
    pub scanned: u64,
    pub copied: u64,
    pub bytes: u64,
    pub issues: u64,
    pub duration_ms: u64,
}

/// Warnings, errors or skips with the same cause, for the "needs attention" list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueGroup {
    pub kind: String,
    pub cause: String,
    pub count: u64,
    /// Up to five example paths.
    pub sample: Vec<String>,
}

/// Everything the run screen shows, in one call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReport {
    pub run: RunSummary,
    pub folders: Vec<FolderStat>,
    /// Log rows per kind. Empty once the detailed log has been pruned.
    pub counts: std::collections::BTreeMap<String, u64>,
    pub issues: Vec<IssueGroup>,
    pub log_rows: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSummary {
    pub id: i64,
    pub job_id: JobId,
    pub started: i64,
    pub finished: Option<i64>,
    pub status: RunStatus,
    pub stats: RunStats,
    pub message: Option<String>,
}

/// A file that is on the NAS but no longer on the source. Awaiting the user's decision.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeletedFile {
    pub job_id: JobId,
    pub dest_path: String,
    pub size: u64,
    pub detected: i64,
}

/// What a check of the NAS copies' contents found. Lists are capped; the `*_total` fields are exact.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecksumReport {
    /// Files Backer has a saved checksum for.
    pub total: u64,
    /// Files looked at (stopping early leaves this below `total`).
    pub checked: u64,
    /// NAS copies whose contents match the checksum saved when they were backed up.
    pub ok: u64,
    /// Bytes read back from the NAS.
    pub bytes: u64,
    /// NAS copies whose size or contents no longer match what was backed up.
    pub damaged: Vec<String>,
    pub damaged_total: u64,
    /// Files Backer backed up that are no longer on the NAS.
    pub missing: Vec<String>,
    pub missing_total: u64,
    /// Files that could not be read from the NAS this time, so they were not checked.
    pub unreadable: Vec<String>,
    pub unreadable_total: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
}

impl ChecksumReport {
    /// Files that are not safely on the NAS.
    pub fn problems(&self) -> u64 {
        self.damaged_total + self.missing_total + self.unreadable_total
    }
}

/// How a check of the NAS copies ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyStatus {
    Running,
    /// Every file matched.
    Ok,
    /// Finished, but some files are damaged, missing or could not be read.
    Problems,
    /// Could not finish (NAS unreachable, wrong password).
    Failed,
    Cancelled,
}

impl VerifyStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyStatus::Running => "running",
            VerifyStatus::Ok => "ok",
            VerifyStatus::Problems => "problems",
            VerifyStatus::Failed => "failed",
            VerifyStatus::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "running" => VerifyStatus::Running,
            "ok" => VerifyStatus::Ok,
            "problems" => VerifyStatus::Problems,
            "failed" => VerifyStatus::Failed,
            "cancelled" => VerifyStatus::Cancelled,
            _ => return None,
        })
    }
}

/// One saved check of a job's NAS copies.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationSummary {
    pub id: i64,
    pub job_id: JobId,
    pub started: i64,
    pub finished: Option<i64>,
    pub status: VerifyStatus,
    /// "manual" or "schedule".
    pub trigger: String,
    pub report: ChecksumReport,
    /// Why it could not finish.
    pub message: Option<String>,
}

/// What a restore test found (issue 63): a random sample of backed-up files was restored from the NAS to a
/// temporary folder and each one compared with the checksum saved when it was backed up. `failed` is capped.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreTestReport {
    /// Files picked for the test.
    pub sampled: u64,
    /// Files restored so far (stopping early leaves this below `sampled`).
    pub restored: u64,
    /// Restored and matching their checksum.
    pub passed: u64,
    /// Bytes read back from the NAS.
    pub bytes: u64,
    /// Files that could not be restored, or came back different: the NAS path and why.
    pub failed: Vec<(String, String)>,
    pub failed_total: u64,
    /// Backed up again while the test ran, so the copy it read was replaced; left out of the result.
    #[serde(default)]
    pub replaced_meanwhile: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
}

/// One restore test, as listed for a job. Ends like a check: ok, problems, failed or cancelled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreTestSummary {
    pub id: i64,
    pub job_id: JobId,
    pub started: i64,
    pub finished: Option<i64>,
    pub status: VerifyStatus,
    /// "manual" or "schedule".
    pub trigger: String,
    pub report: RestoreTestReport,
    /// Why it could not finish.
    pub message: Option<String>,
}

/// Name of the marker file that proves the destination is the real NAS and not an empty mount point.
pub const DEST_MARKER: &str = ".backer-destination";

/// True when two NAS folders are the same folder or one is inside the other. NAS shares are usually
/// case-insensitive, so letter case is ignored.
pub fn dests_overlap(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_matches('/').to_lowercase(), b.trim_matches('/').to_lowercase());
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn job(source: &str, dest: &str) -> Job {
        Job { id: 1, name: "j".into(), folders: vec![FolderPair { source: source.into(), dest: dest.into() }], dest_root: "x".into(),
            schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None }
    }
    #[test]
    fn dest_must_be_forward_slash_relative() {
        let abs = if cfg!(windows) { r"C:\Users\h\Docs" } else { "/Users/h/Docs" };
        assert!(job(abs, "mac/Docs").validate().is_ok());
        assert!(job(abs, r"mac\Docs").validate().is_err());
        assert!(job(abs, "../Docs").validate().is_err());
        assert!(job("relative/path", "mac/Docs").validate().is_err());
    }

    #[test]
    fn minutes_and_monthly_ranges() {
        let abs = if cfg!(windows) { r"C:\Users\h\Docs" } else { "/Users/h/Docs" };
        let with = |s: Schedule| { let mut j = job(abs, "mac/Docs"); j.schedule = s; j.validate() };
        assert!(with(Schedule::EveryMinutes { minutes: 15 }).is_ok());
        assert!(with(Schedule::EveryMinutes { minutes: 4 }).is_err());
        assert!(with(Schedule::EveryMinutes { minutes: 1441 }).is_err());
        assert!(with(Schedule::Monthly { day: 31, hour: 2, minute: 0 }).is_ok());
        assert!(with(Schedule::Monthly { day: 0, hour: 2, minute: 0 }).is_err());
        assert!(with(Schedule::Monthly { day: 32, hour: 2, minute: 0 }).is_err());
        assert!(with(Schedule::Monthly { day: 1, hour: 24, minute: 0 }).is_err());
        assert!(with(Schedule::OnChange { quiet_secs: 60 }).is_ok());
        assert!(with(Schedule::OnChange { quiet_secs: 29 }).is_err());
        assert!(with(Schedule::OnChange { quiet_secs: 3601 }).is_err());
        assert_eq!(serde_json::to_string(&Schedule::OnChange { quiet_secs: 60 }).unwrap(), r#"{"kind":"on_change","quiet_secs":60}"#);
        // Serde shape the UI and MCP rely on.
        assert_eq!(serde_json::to_string(&Schedule::EveryMinutes { minutes: 15 }).unwrap(), r#"{"kind":"every_minutes","minutes":15}"#);
        assert_eq!(serde_json::to_string(&Schedule::Monthly { day: 1, hour: 2, minute: 30 }).unwrap(), r#"{"kind":"monthly","day":1,"hour":2,"minute":30}"#);
    }
    #[test]
    fn invalid_exclude_pattern_fails_validation() {
        let abs = if cfg!(windows) { r"C:\Users\h\Docs" } else { "/Users/h/Docs" };
        let mut j = job(abs, "mac/Docs");
        j.exclude_names = vec!["*.tmp".into(), "node_modules/".into()];
        assert!(j.validate().is_ok());
        j.exclude_names.push("[oops".into());
        assert!(j.validate().unwrap_err().to_string().contains("[oops"));
    }
    #[test]
    fn jobs_saved_without_excludes_still_load() {
        let j: Job = serde_json::from_str(r#"{"id":1,"name":"j","folders":[],"dest_root":"x","schedule":{"kind":"manual"},"paused":false,"catch_up":true,"max_file_bytes":null}"#).unwrap();
        assert!(j.exclude_names.is_empty());
    }
}
