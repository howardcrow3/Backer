//! Scheduled database backups for High Turtle desktop apps (Golden, CeeVee, Backer).
//!
//! The app owns its database; this crate owns everything around it:
//! - [`BackupSettings`]: how often (off, daily, weekly, monthly), when, where, and how many to keep.
//!   The default is weekly on Sunday at 2 AM local time, keeping the 10 newest.
//! - [`BackupStatus`]: when the last backup ran, whether it worked, and the file it wrote.
//! - [`is_due`]: whether a backup should run now, which also catches up a run that was missed
//!   because the computer was off or the app was closed.
//! - [`run_backup`]: names the file, has the app write its snapshot to a temporary name, renames
//!   it into place only when it is complete, then deletes the oldest backups past the limit.
//!   Only files this crate named are ever deleted.
//! - [`cloud_service`]: whether a folder is synced to a cloud service (iCloud Drive, Dropbox,
//!   OneDrive, Google Drive, Box), so an app with a local-only mode can say so.
//!
//! Times are local wall-clock times (`NaiveDateTime`), because "2 AM on Sunday" means the
//! person's own 2 AM.
use chrono::{Datelike, Duration, Months, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod cloud;
pub use cloud::cloud_service;

/// The default number of backups kept.
pub const DEFAULT_KEEP: u32 = 10;
/// The most backups the settings allow keeping.
pub const MAX_KEEP: u32 = 100;
/// After a failed backup, wait this long before trying again.
pub const RETRY_AFTER_MINUTES: i64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    /// Only when the person presses "Back up now".
    Off,
    Daily,
    #[default]
    Weekly,
    Monthly,
}

/// What the person chose in Settings. Stored by the app as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupSettings {
    pub frequency: Frequency,
    /// Day of the week for weekly backups: 0 is Sunday, 6 is Saturday.
    pub weekday: u8,
    /// Day of the month for monthly backups, 1 to 28 so every month has it.
    pub day_of_month: u8,
    /// Hour of the day, 0 to 23, in local time.
    pub hour: u8,
    pub minute: u8,
    /// Where backups go. `None` means the app's default folder.
    pub folder: Option<String>,
    /// How many backups to keep, newest first. Older ones are deleted after each backup.
    pub keep: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings {
            frequency: Frequency::Weekly,
            weekday: 0,
            day_of_month: 1,
            hour: 2,
            minute: 0,
            folder: None,
            keep: DEFAULT_KEEP,
        }
    }
}

impl BackupSettings {
    /// Read settings saved as JSON; anything missing or unreadable falls back to the default.
    pub fn from_json(text: Option<&str>) -> BackupSettings {
        text.and_then(|t| serde_json::from_str::<BackupSettings>(t).ok())
            .map(BackupSettings::normalized)
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Check settings from the screen, with a plain-words error for each bad value.
    pub fn validated(self) -> Result<BackupSettings, String> {
        if self.weekday > 6 {
            return Err("Pick a day of the week.".into());
        }
        if !(1..=28).contains(&self.day_of_month) {
            return Err("Pick a day of the month from 1 to 28.".into());
        }
        if self.hour > 23 || self.minute > 59 {
            return Err("Pick a time of day.".into());
        }
        if !(1..=MAX_KEEP).contains(&self.keep) {
            return Err(format!("Keep between 1 and {MAX_KEEP} backups."));
        }
        if let Some(f) = &self.folder {
            if f.trim().is_empty() {
                return Ok(BackupSettings {
                    folder: None,
                    ..self
                });
            }
            if !Path::new(f.trim()).is_absolute() {
                return Err("Choose a full folder path for backups.".into());
            }
        }
        Ok(BackupSettings {
            folder: self.folder.map(|f| f.trim().to_string()),
            ..self
        })
    }

    /// Pull every value into range (for settings read back from storage).
    pub fn normalized(self) -> BackupSettings {
        BackupSettings {
            weekday: self.weekday.min(6),
            day_of_month: self.day_of_month.clamp(1, 28),
            hour: self.hour.min(23),
            minute: self.minute.min(59),
            keep: self.keep.clamp(1, MAX_KEEP),
            folder: self.folder.filter(|f| !f.trim().is_empty()),
            ..self
        }
    }

    /// The folder backups go to: the chosen one, or `default_folder`.
    pub fn folder_or(&self, default_folder: &Path) -> PathBuf {
        match &self.folder {
            Some(f) => PathBuf::from(f),
            None => default_folder.to_path_buf(),
        }
    }

    fn at(&self, day: NaiveDate) -> NaiveDateTime {
        day.and_time(
            NaiveTime::from_hms_opt(self.hour.min(23) as u32, self.minute.min(59) as u32, 0)
                .unwrap_or(NaiveTime::MIN),
        )
    }

    /// The latest scheduled time at or before `now`, or `None` when backups are off.
    pub fn previous_slot(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let today = now.date();
        match self.frequency {
            Frequency::Off => None,
            Frequency::Daily => {
                let slot = self.at(today);
                Some(if slot > now {
                    slot - Duration::days(1)
                } else {
                    slot
                })
            }
            Frequency::Weekly => {
                let have = today.weekday().num_days_from_sunday() as i64;
                let back = (have - self.weekday.min(6) as i64).rem_euclid(7);
                let slot = self.at(today - Duration::days(back));
                Some(if slot > now {
                    slot - Duration::days(7)
                } else {
                    slot
                })
            }
            Frequency::Monthly => {
                let day = self.day_of_month.clamp(1, 28) as u32;
                let this_month = NaiveDate::from_ymd_opt(today.year(), today.month(), day)?;
                let slot = self.at(this_month);
                if slot > now {
                    Some(self.at(this_month.checked_sub_months(Months::new(1))?))
                } else {
                    Some(slot)
                }
            }
        }
    }

    /// The next scheduled time after `now`, or `None` when backups are off.
    pub fn next_slot(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        let prev = self.previous_slot(now)?;
        match self.frequency {
            Frequency::Off => None,
            Frequency::Daily => Some(prev + Duration::days(1)),
            Frequency::Weekly => Some(prev + Duration::days(7)),
            Frequency::Monthly => Some(self.at(prev.date().checked_add_months(Months::new(1))?)),
        }
    }
}

/// What happened last. Stored by the app as JSON beside the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupStatus {
    /// When the schedule started counting: first run, or the last time the settings changed.
    /// A scheduled time before this is never "missed".
    pub since: Option<NaiveDateTime>,
    pub last_attempt: Option<NaiveDateTime>,
    pub last_success: Option<NaiveDateTime>,
    /// The file the last good backup wrote.
    pub last_file: Option<String>,
    pub last_bytes: Option<u64>,
    /// Why the last attempt failed; `None` when it worked.
    pub last_error: Option<String>,
}

impl BackupStatus {
    pub fn from_json(text: Option<&str>) -> BackupStatus {
        text.and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Start counting from `now` if nothing has been counted yet (first run).
    pub fn start(mut self, now: NaiveDateTime) -> BackupStatus {
        if self.since.is_none() {
            self.since = Some(now);
        }
        self
    }

    /// The settings changed: count from now, so a new schedule doesn't fire for a time that
    /// passed before it existed.
    pub fn restart(mut self, now: NaiveDateTime) -> BackupStatus {
        self.since = Some(now);
        self
    }

    pub fn succeeded(mut self, at: NaiveDateTime, outcome: &BackupOutcome) -> BackupStatus {
        self.last_attempt = Some(at);
        self.last_success = Some(at);
        self.last_file = Some(outcome.path.to_string_lossy().to_string());
        self.last_bytes = Some(outcome.bytes);
        self.last_error = None;
        self
    }

    pub fn failed(mut self, at: NaiveDateTime, error: &str) -> BackupStatus {
        self.last_attempt = Some(at);
        self.last_error = Some(error.to_string());
        self
    }

    /// True when the last attempt failed.
    pub fn failing(&self) -> bool {
        self.last_error.is_some()
    }
}

/// Should a scheduled backup run now?
///
/// It is due when a scheduled time has passed since the last good backup (or since the
/// schedule started), which also covers a time missed while the computer was off: the next
/// check after launch finds it. After a failure it waits [`RETRY_AFTER_MINUTES`] before trying
/// again, so a missing drive isn't retried every minute.
pub fn is_due(settings: &BackupSettings, status: &BackupStatus, now: NaiveDateTime) -> bool {
    let Some(slot) = settings.previous_slot(now) else {
        return false;
    };
    let baseline = match (status.since, status.last_success) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    if baseline.is_some_and(|b| b >= slot) {
        return false;
    }
    if let Some(tried) = status.last_attempt {
        if status.failing() && tried >= slot && now - tried < Duration::minutes(RETRY_AFTER_MINUTES)
        {
            return false;
        }
    }
    true
}

/// How backup files are named: `<prefix>-backup-YYYY-MM-DD-HHMMSS.<extension>`, so they sort by
/// time and can never be mistaken for anything else in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Naming {
    pub prefix: String,
    pub extension: String,
}

impl Naming {
    pub fn new(prefix: &str, extension: &str) -> Naming {
        Naming {
            prefix: prefix.to_string(),
            extension: extension.trim_start_matches('.').to_string(),
        }
    }

    pub fn file_name(&self, at: NaiveDateTime, copy: u32) -> String {
        let stamp = at.format("%Y-%m-%d-%H%M%S");
        if copy <= 1 {
            format!("{}-backup-{stamp}.{}", self.prefix, self.extension)
        } else {
            format!("{}-backup-{stamp}-{copy}.{}", self.prefix, self.extension)
        }
    }

    /// When the backup named `name` was taken, if this crate named it.
    pub fn parse(&self, name: &str) -> Option<NaiveDateTime> {
        let rest = name
            .strip_prefix(&self.prefix)?
            .strip_prefix("-backup-")?
            .strip_suffix(&self.extension)?
            .strip_suffix('.')?;
        let (stamp, copy) = match rest.get(17..) {
            Some("") => (rest, None),
            Some(tail) => (&rest[..17], Some(tail.strip_prefix('-')?)),
            None => return None,
        };
        if let Some(c) = copy {
            if c.is_empty() || !c.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d-%H%M%S").ok()
    }
}

/// One backup file in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub path: PathBuf,
    pub name: String,
    pub taken: NaiveDateTime,
    pub bytes: u64,
}

/// The backups in `folder` this crate named, newest first. A missing folder has none.
pub fn list_backups(folder: &Path, naming: &Naming) -> Vec<BackupFile> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let mut out: Vec<BackupFile> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let taken = naming.parse(&name)?;
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| BackupFile {
                path: e.path(),
                name,
                taken,
                bytes: meta.len(),
            })
        })
        .collect();
    // Name order is time order (copies of the same second sort after the first).
    out.sort_by(|a, b| {
        b.taken
            .cmp(&a.taken)
            .then_with(|| copy_number(&b.name).cmp(&copy_number(&a.name)))
    });
    out
}

fn copy_number(name: &str) -> u32 {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    // A stamp ends in six digits; a copy adds "-N" after it.
    match stem.rsplit_once('-') {
        Some((head, n)) if head.len() >= 6 && n.len() < 6 => n.parse().unwrap_or(1),
        _ => 1,
    }
}

/// Delete the oldest backups so `keep` remain. Returns the files deleted.
pub fn prune(folder: &Path, naming: &Naming, keep: u32) -> Vec<PathBuf> {
    let keep = keep.max(1) as usize;
    list_backups(folder, naming)
        .into_iter()
        .skip(keep)
        .filter(|f| std::fs::remove_file(&f.path).is_ok())
        .map(|f| f.path)
        .collect()
}

/// What a backup wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupOutcome {
    pub path: PathBuf,
    pub bytes: u64,
    /// Older backups deleted to stay within the limit.
    pub removed: Vec<PathBuf>,
}

/// Take a backup into `folder` now.
///
/// `snapshot` must write a complete copy of the database to the path it is given (which does
/// not exist yet). It writes to a temporary name; only a finished, non-empty file is renamed
/// to its backup name, so a crash or a full disk never leaves a half backup that counts toward
/// the limit. Then the oldest backups past `keep` are deleted.
///
/// An app whose database is async uses [`PendingBackup`] directly: `begin`, await its own
/// snapshot into `pending.temp_path()`, then `finish`.
pub fn run_backup(
    folder: &Path,
    naming: &Naming,
    now: NaiveDateTime,
    keep: u32,
    snapshot: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<BackupOutcome, String> {
    let pending = PendingBackup::begin(folder, naming, now)?;
    let written = snapshot(pending.temp_path());
    pending.finish(written, keep)
}

/// A backup between choosing its name and the snapshot being written.
#[derive(Debug)]
pub struct PendingBackup {
    folder: PathBuf,
    naming: Naming,
    path: PathBuf,
    tmp: PathBuf,
}

impl PendingBackup {
    /// Make the folder and pick a name no other backup has.
    pub fn begin(
        folder: &Path,
        naming: &Naming,
        now: NaiveDateTime,
    ) -> Result<PendingBackup, String> {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Couldn't open the backup folder {}: {e}", folder.display()))?;
        let mut copy = 1;
        let path = loop {
            let p = folder.join(naming.file_name(now, copy));
            if !p.exists() {
                break p;
            }
            copy += 1;
        };
        let tmp = folder.join(format!(
            ".{}.partial",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("backup")
        ));
        let _ = std::fs::remove_file(&tmp);
        Ok(PendingBackup {
            folder: folder.to_path_buf(),
            naming: naming.clone(),
            path,
            tmp,
        })
    }

    /// Where the snapshot must be written (it does not exist yet).
    pub fn temp_path(&self) -> &Path {
        &self.tmp
    }

    /// Given how writing the snapshot went: keep a complete, non-empty file under its backup
    /// name and delete the oldest backups past `keep`; on any failure remove the partial file
    /// and delete nothing.
    pub fn finish(self, written: Result<(), String>, keep: u32) -> Result<BackupOutcome, String> {
        let saved = written.and_then(|()| {
            let bytes = std::fs::metadata(&self.tmp)
                .map_err(|e| format!("The backup wasn't written: {e}"))?
                .len();
            if bytes == 0 {
                return Err("The backup came out empty.".to_string());
            }
            std::fs::rename(&self.tmp, &self.path)
                .map_err(|e| format!("Couldn't save the backup: {e}"))?;
            Ok(bytes)
        });
        let bytes = match saved {
            Ok(b) => b,
            Err(e) => {
                let _ = std::fs::remove_file(&self.tmp);
                return Err(e);
            }
        };
        let removed = prune(&self.folder, &self.naming, keep);
        Ok(BackupOutcome {
            path: self.path,
            bytes,
            removed,
        })
    }
}

/// What a Settings screen shows: the settings, what happened last, when the next one runs,
/// and the backups in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupOverview {
    pub settings: BackupSettings,
    pub status: BackupStatus,
    /// The folder in use (the chosen one or the default).
    pub folder: String,
    pub default_folder: String,
    pub next_run: Option<NaiveDateTime>,
    /// Set when the folder is synced to a cloud service (its name).
    pub cloud_service: Option<String>,
    pub backups: Vec<BackupFile>,
}

impl BackupOverview {
    pub fn build(
        settings: BackupSettings,
        status: BackupStatus,
        default_folder: &Path,
        naming: &Naming,
        now: NaiveDateTime,
    ) -> BackupOverview {
        let folder = settings.folder_or(default_folder);
        BackupOverview {
            next_run: if is_due(&settings, &status, now) {
                // Overdue: the next check (within a minute) runs it.
                Some(now)
            } else {
                settings.next_slot(now)
            },
            cloud_service: cloud_service(&folder).map(String::from),
            backups: list_backups(&folder, naming),
            folder: folder.to_string_lossy().to_string(),
            default_folder: default_folder.to_string_lossy().to_string(),
            settings,
            status,
        }
    }
}

#[cfg(test)]
mod tests;
