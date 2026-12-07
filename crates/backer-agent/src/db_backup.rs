//! Backups of Backer's own state database (jobs, run history, the deleted-files list), separate
//! from the user's backup jobs. By default every Sunday at 2 AM local time, keeping the 10 newest,
//! in `<data folder>/Backups`. The schedule, catch-up and retention come from the shared
//! `turtle-backup` crate (the same one Golden and CeeVee use).
//!
//! Settings and status live in `db-backup.json` beside the database, so they are not inside the
//! copies themselves. The scheduler calls [`Agent::db_backup_tick`] every 30 seconds and after
//! wake, so a backup missed while the computer was off or asleep runs at the next tick.
use crate::Agent;
use chrono::NaiveDateTime;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use turtle_backup::{BackupOutcome, BackupOverview, BackupSettings, BackupStatus, Naming};

/// Backup files are `backer-state-backup-YYYY-MM-DD-HHMMSS.sqlite`.
pub fn naming() -> Naming {
    Naming::new("backer-state", "sqlite")
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    settings: BackupSettings,
    status: BackupStatus,
}

impl Agent {
    fn db_backup_file(&self) -> PathBuf {
        self.db_path.with_file_name("db-backup.json")
    }

    /// The default folder: `Backups` in Backer's data folder.
    pub fn db_backup_default_folder(&self) -> PathBuf {
        self.db_path.with_file_name("Backups")
    }

    /// `now` as a wall-clock time in the agent's time zone.
    fn local(&self, now: Timestamp) -> NaiveDateTime {
        let dt = now.to_zoned(self.tz.clone()).datetime();
        chrono::NaiveDate::from_ymd_opt(dt.year() as i32, dt.month() as u32, dt.day() as u32)
            .and_then(|d| d.and_hms_opt(dt.hour() as u32, dt.minute() as u32, dt.second() as u32))
            .unwrap_or_default()
    }

    fn load_db_backup(&self, now: NaiveDateTime) -> Saved {
        let mut saved: Saved = std::fs::read_to_string(self.db_backup_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        saved.settings = saved.settings.normalized();
        if saved.status.since.is_none() {
            // The first time: start counting now, so the first backup is the next scheduled one.
            saved.status = saved.status.start(now);
            let _ = self.save_db_backup(&saved);
        }
        saved
    }

    fn save_db_backup(&self, saved: &Saved) -> Result<(), String> {
        let text = serde_json::to_string_pretty(saved).map_err(|e| e.to_string())?;
        let tmp = self.db_backup_file().with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.db_backup_file()).map_err(|e| e.to_string())
    }

    fn db_backup_view(&self, saved: Saved, now: NaiveDateTime) -> Value {
        let o = BackupOverview::build(saved.settings, saved.status, &self.db_backup_default_folder(), &naming(), now);
        serde_json::to_value(o).unwrap_or(Value::Null)
    }

    /// What Settings, Database backups shows.
    pub fn db_backup_status(&self, now: Timestamp) -> Value {
        let now = self.local(now);
        self.db_backup_view(self.load_db_backup(now), now)
    }

    /// Save new settings. The schedule counts from now, so changing it doesn't set off a backup
    /// for a time that has already passed.
    pub fn set_db_backup_settings(&self, settings: Value, now: Timestamp) -> Result<Value, String> {
        let now = self.local(now);
        let settings: BackupSettings = serde_json::from_value(settings).map_err(|e| format!("bad settings: {e}"))?;
        let settings = settings.validated()?;
        if let Some(f) = &settings.folder {
            let p = std::path::Path::new(f);
            if p.exists() && !p.is_dir() {
                return Err("That backup location is a file, not a folder.".into());
            }
        }
        let mut saved = self.load_db_backup(now);
        saved.settings = settings;
        saved.status = saved.status.restart(now);
        self.save_db_backup(&saved)?;
        Ok(self.db_backup_view(saved, now))
    }

    /// Back up the state database now, whatever the schedule says.
    pub fn db_back_up_now(&self, now: Timestamp) -> Result<Value, String> {
        let now = self.local(now);
        self.take_db_backup(now)?;
        Ok(self.db_backup_view(self.load_db_backup(now), now))
    }

    /// Run a due state-database backup (including one missed while the computer was off).
    /// `None` when nothing was due. A failure posts one notification when backups start failing.
    pub fn db_backup_tick(&self, now: Timestamp) -> Option<Result<BackupOutcome, String>> {
        let now = self.local(now);
        let saved = self.load_db_backup(now);
        if !turtle_backup::is_due(&saved.settings, &saved.status, now) {
            return None;
        }
        let was_failing = saved.status.failing();
        let result = self.take_db_backup(now);
        if result.is_err() && !was_failing {
            self.notifier.notify("Backer", "A backup of Backer's own settings and history didn't work. Open Settings to see why.");
        }
        Some(result)
    }

    fn take_db_backup(&self, now: NaiveDateTime) -> Result<BackupOutcome, String> {
        let mut saved = self.load_db_backup(now);
        let folder = saved.settings.folder_or(&self.db_backup_default_folder());
        let result = turtle_backup::run_backup(&folder, &naming(), now, saved.settings.keep, |dest| {
            self.store().and_then(|s| s.snapshot_to(dest)).map_err(|e| e.to_string())
        });
        saved.status = match &result {
            Ok(outcome) => saved.status.succeeded(now, outcome),
            Err(e) => saved.status.failed(now, e),
        };
        self.save_db_backup(&saved)?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::RecordingNotifier;
    use jiff::tz::TimeZone;
    use std::sync::Arc;

    /// A UTC timestamp for a wall-clock time; the test agents run in UTC.
    fn at(s: &str) -> Timestamp {
        format!("{s}:00Z").replace(' ', "T").parse().unwrap()
    }

    fn files(dir: &std::path::Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|r| r.map(|e| e.unwrap().file_name().into_string().unwrap()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    fn agent(dir: &std::path::Path) -> (Arc<Agent>, Arc<RecordingNotifier>) {
        let n = Arc::new(RecordingNotifier::default());
        let a = Agent::new_sync_with(dir.join("state.sqlite"), TimeZone::UTC, crate::retry::RetryPolicy::default(), n.clone()).unwrap();
        (a, n)
    }

    #[test]
    fn defaults_are_weekly_sunday_2am_keep_10_in_the_data_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = agent(dir.path());
        let v = a.db_backup_status(at("2026-12-09 15:00"));
        assert_eq!(v["settings"]["frequency"], "weekly");
        assert_eq!(v["settings"]["weekday"], 0);
        assert_eq!(v["settings"]["hour"], 2);
        assert_eq!(v["settings"]["keep"], 10);
        assert_eq!(v["nextRun"], "2026-12-13T02:00:00");
        assert_eq!(v["folder"], dir.path().join("Backups").to_string_lossy().as_ref());
    }

    #[test]
    fn back_up_now_copies_the_state_database() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = agent(dir.path());
        let v = a.db_back_up_now(at("2026-12-09 15:00")).unwrap();
        assert_eq!(v["status"]["lastSuccess"], "2026-12-09T15:00:00");
        assert_eq!(files(&dir.path().join("Backups")), ["backer-state-backup-2026-12-09-150000.sqlite"]);
        assert!(backer_store::Store::open(&dir.path().join("Backups/backer-state-backup-2026-12-09-150000.sqlite")).is_ok());
        // Settings and status are kept beside the database, not inside the copies.
        assert!(dir.path().join("db-backup.json").exists());
    }

    #[test]
    fn the_schedule_runs_when_due_and_catches_up_once() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = agent(dir.path());
        a.db_backup_status(at("2026-12-09 15:00"));
        assert!(a.db_backup_tick(at("2026-12-13 01:59")).is_none());
        assert!(a.db_backup_tick(at("2026-12-13 02:00")).unwrap().is_ok());
        assert!(a.db_backup_tick(at("2026-12-13 02:00")).is_none());
        // Asleep all the next Sunday, woken on Tuesday.
        assert!(a.db_backup_tick(at("2026-12-22 08:30")).unwrap().is_ok());
        assert!(a.db_backup_tick(at("2026-12-22 08:31")).is_none());
        assert_eq!(files(&dir.path().join("Backups")).len(), 2);
    }

    #[test]
    fn settings_are_checked_saved_and_kept_count_applies() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = tempfile::tempdir().unwrap();
        let (a, _) = agent(dir.path());
        let s = serde_json::json!({"frequency": "daily", "weekday": 0, "dayOfMonth": 1, "hour": 23, "minute": 0, "folder": chosen.path(), "keep": 2});
        let v = a.set_db_backup_settings(s, at("2026-12-01 00:00")).unwrap();
        assert_eq!(v["settings"]["frequency"], "daily");
        assert_eq!(v["nextRun"], "2026-12-01T23:00:00");
        for d in 1..=4 {
            a.db_back_up_now(at(&format!("2026-12-0{d} 12:00"))).unwrap();
        }
        assert_eq!(files(chosen.path()), ["backer-state-backup-2026-12-03-120000.sqlite", "backer-state-backup-2026-12-04-120000.sqlite"]);
        let bad = serde_json::json!({"frequency": "daily", "keep": 0});
        assert!(a.set_db_backup_settings(bad, at("2026-12-05 00:00")).unwrap_err().contains("Keep between"));
        assert!(a.set_db_backup_settings(serde_json::json!({"frequency": "hourly"}), at("2026-12-05 00:00")).is_err());
        assert_eq!(a.db_backup_status(at("2026-12-05 00:00"))["settings"]["keep"], 2);
    }

    #[test]
    fn a_failure_notifies_once_and_retries_after_an_hour() {
        let dir = tempfile::tempdir().unwrap();
        let (a, n) = agent(dir.path());
        let blocker = dir.path().join("blocked");
        std::fs::write(&blocker, b"x").unwrap();
        let s = serde_json::json!({"frequency": "weekly", "folder": blocker.join("sub")});
        a.set_db_backup_settings(s, at("2026-12-09 15:00")).unwrap();
        assert!(a.db_backup_tick(at("2026-12-13 02:00")).unwrap().is_err());
        let v = a.db_backup_status(at("2026-12-13 02:05"));
        assert!(v["status"]["lastError"].as_str().unwrap().contains("backup folder"));
        assert!(a.db_backup_tick(at("2026-12-13 02:30")).is_none());
        assert!(a.db_backup_tick(at("2026-12-13 03:00")).unwrap().is_err());
        assert_eq!(n.0.lock().unwrap().len(), 1, "one notification, not one per retry");
    }

    #[test]
    fn wall_clock_follows_the_agent_time_zone() {
        let dir = tempfile::tempdir().unwrap();
        let a = Agent::new_sync(dir.path().join("state.sqlite"), TimeZone::get("America/Los_Angeles").unwrap()).unwrap();
        // 10:00 UTC is 2 AM in Los Angeles in December.
        assert_eq!(a.local(at("2026-12-13 10:00")).to_string(), "2026-12-13 02:00:00");
    }
}

#[cfg(test)]
mod ipc_tests {
    use crate::{handle_ui, Agent};
    use serde_json::json;

    #[test]
    fn the_app_can_read_change_and_run_database_backups() {
        let dir = tempfile::tempdir().unwrap();
        let a = Agent::new_sync(dir.path().join("state.sqlite"), jiff::tz::TimeZone::UTC).unwrap();
        let v = handle_ui(&a, &json!({"method": "db_backup_status"}));
        assert_eq!(v["result"]["settings"]["frequency"], "weekly", "{v}");
        let s = json!({"frequency": "monthly", "weekday": 0, "dayOfMonth": 15, "hour": 2, "minute": 0, "folder": null, "keep": 3});
        let v = handle_ui(&a, &json!({"method": "set_db_backup_settings", "params": {"settings": s}}));
        assert_eq!(v["result"]["settings"]["dayOfMonth"], 15, "{v}");
        let v = handle_ui(&a, &json!({"method": "db_back_up_now"}));
        assert_eq!(v["result"]["backups"].as_array().map(Vec::len), Some(1), "{v}");
    }
}
