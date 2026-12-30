//! Issue 62: a backup that stops moving is ended, not left hanging. Each running backup carries a [`Watch`] that the
//! engine (per file) and the connectors (per chunk copied) keep stamping. The scheduler tick looks at every running
//! backup, and one that has gone [`STALL_SECS`] without either is marked failed as stalled, with a note saying where
//! it stopped, and the person is notified. Its slot is freed so other backups can go ahead.
use backer_core::RunStats;
use backer_engine::Progress;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

/// No bytes copied and no file looked at for this long means the run is stuck.
pub const STALL_SECS: i64 = 15 * 60;

#[derive(Default)]
pub struct Watch {
    /// Last time anything moved, in seconds since 1970. Shared with the connector heartbeat on the run's thread.
    pub clock: Arc<AtomicI64>,
    /// The run's id once the engine has recorded it; 0 before (while waiting for an unreachable NAS, which has its own retry rules).
    run: AtomicI64,
    /// What it was doing, and on which file or folder.
    place: Mutex<(&'static str, String)>,
    stats: Mutex<RunStats>,
    /// Set by the watchdog when it ended the run.
    pub stalled: AtomicBool,
}

impl Progress for Watch {
    fn update(&self, stats: &RunStats) {
        *self.stats.lock().unwrap() = stats.clone();
        self.touch();
    }
    fn started(&self, run: i64) {
        self.run.store(run, Ordering::SeqCst);
        self.touch();
    }
    fn at(&self, doing: &'static str, path: &str) {
        let mut p = self.place.lock().unwrap();
        p.0 = doing;
        p.1.clear();
        p.1.push_str(path);
        drop(p);
        self.touch();
    }
}

impl Watch {
    fn touch(&self) {
        self.clock.store(backer_connector::heartbeat::now_secs(), Ordering::Relaxed);
    }

    /// The run id, when the run has been idle for [`STALL_SECS`] or more at `now`.
    pub fn stalled_run(&self, now: i64) -> Option<i64> {
        let run = self.run.load(Ordering::SeqCst);
        (run > 0 && !self.stalled.load(Ordering::SeqCst) && now - self.clock.load(Ordering::Relaxed) >= STALL_SECS).then_some(run)
    }

    pub fn place(&self) -> (&'static str, String) {
        self.place.lock().unwrap().clone()
    }

    pub fn stats(&self) -> RunStats {
        self.stats.lock().unwrap().clone()
    }
}

/// Minutes, for messages.
pub fn minutes(secs: i64) -> i64 {
    (secs / 60).max(1)
}

/// The run's message (shown in the run list) and the log row's detail, for a run that stopped at `place`.
pub fn describe(place: &(&'static str, String), idle_secs: i64) -> (String, String) {
    let (doing, path) = place;
    let mins = minutes(idle_secs);
    let at = if path.is_empty() { String::new() } else { format!(" while {doing} {path}") };
    let message = format!("Stalled: no progress for {mins} minutes{at}");
    let detail = format!("No progress for {mins} minutes while {doing}. Backer stopped this backup; files already copied are safe on your NAS.");
    (message, detail)
}

/// The notification for a stalled run.
pub fn notice(job_name: &str, place: &(&'static str, String), idle_secs: i64) -> (String, String) {
    let (doing, path) = place;
    let mins = minutes(idle_secs);
    let file = std::path::Path::new(path).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let where_ = if file.is_empty() { String::new() } else { format!(" while {doing} {file}") };
    (
        format!("Backup of \"{job_name}\" stalled"),
        format!("No progress for {mins} minutes{where_}. Backer stopped it and will try again at the next scheduled backup."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watch_is_only_stalled_after_the_run_starts_and_goes_quiet() {
        let w = Watch::default();
        let now = backer_connector::heartbeat::now_secs();
        assert_eq!(w.stalled_run(now + STALL_SECS * 10), None, "not started: the NAS retry wait is not a stall");
        w.started(7);
        assert_eq!(w.stalled_run(now + STALL_SECS - 5), None);
        assert_eq!(w.stalled_run(now + STALL_SECS + 5), Some(7));
        // Bytes moving (the connector heartbeat) keep it alive.
        w.clock.store(now + STALL_SECS, Ordering::Relaxed);
        assert_eq!(w.stalled_run(now + STALL_SECS + 5), None);
        w.stalled.store(true, Ordering::SeqCst);
        assert_eq!(w.stalled_run(now + STALL_SECS * 10), None, "reported once");
    }

    #[test]
    fn messages_say_where_it_stopped() {
        let place = ("copying", "/Users/h/Movies/trip.mov".to_string());
        let (msg, detail) = describe(&place, 16 * 60);
        assert_eq!(msg, "Stalled: no progress for 16 minutes while copying /Users/h/Movies/trip.mov");
        assert!(detail.contains("files already copied are safe"), "{detail}");
        let (title, body) = notice("Movies", &place, 15 * 60);
        assert_eq!(title, "Backup of \"Movies\" stalled");
        assert!(body.contains("15 minutes while copying trip.mov") && body.contains("try again"), "{body}");
        let (msg, _) = describe(&("connecting to the NAS", String::new()), 900);
        assert_eq!(msg, "Stalled: no progress for 15 minutes");
    }
}
