//! Issue 63: the monthly restore test. A check (integrity.rs) proves the NAS copies match; this proves the way back
//! works. It picks a random sample of backed-up files, restores them from the NAS into a temporary folder, compares
//! each with the checksum saved when it was backed up, and deletes the sample. Read-only on the NAS, and it never
//! touches the source folders. On by default (monthly), like the weekly check.
use crate::{es, now_ts, Agent};
use backer_core::*;
use backer_restore::Sample;
use jiff::Timestamp;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Files restored per test.
pub const SAMPLE_FILES: u32 = 50;
/// Bigger files are not picked, and a test reads at most `SAMPLE_BUDGET` bytes, so it stays a few minutes' work.
pub const SAMPLE_MAX_FILE: u64 = 1 << 30;
pub const SAMPLE_BUDGET: u64 = 2 << 30;
/// Saved tests kept per job.
const KEEP_TESTS: u32 = 24;

struct Active {
    job_id: JobId,
    id: i64,
    cancel: Arc<AtomicBool>,
    done: Arc<AtomicU64>,
    total: u64,
}

#[derive(Default)]
pub struct RestoreTests {
    /// One test at a time.
    active: Mutex<Option<Active>>,
    /// Scheduled tests that were due but found the job (or the agent) busy; tried again at every tick.
    pending: Mutex<std::collections::HashSet<JobId>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TestStart {
    Started,
    /// Another restore test is running.
    Busy,
}

/// Restore tests run monthly or weekly at most often, like checks.
fn check_schedule(job: &Job, s: &Schedule) -> std::result::Result<(), String> {
    if matches!(s, Schedule::EveryMinutes { .. } | Schedule::EveryHours { .. } | Schedule::OnChange { .. }) {
        return Err("Choose days, weeks or months for the restore test.".into());
    }
    let mut j = job.clone();
    j.schedule = s.clone();
    j.validate().map_err(es)
}

impl Agent {
    /// Starts a restore test of the job in the background. A manual start that cannot go ahead says why; a scheduled
    /// one waits for the next tick.
    pub fn start_restore_test(self: &Arc<Self>, id: JobId, trigger: Trigger) -> std::result::Result<TestStart, String> {
        let store = self.store().map_err(es)?;
        let job = self.require_job(&store, id)?;
        let busy = |why: &str| if trigger == Trigger::Schedule { Ok(TestStart::Busy) } else { Err(why.to_string()) };
        if self.is_running(id) {
            return busy("This job is backing up right now. Test the restore when the backup has finished.");
        }
        if self.restoring(id) {
            return busy("Backer is restoring files for this job. Test the restore when that has finished.");
        }
        let picked = store.sample_files(id, SAMPLE_FILES, SAMPLE_MAX_FILE, SAMPLE_BUDGET).map_err(es)?;
        if picked.is_empty() {
            return Err("Nothing has been backed up for this job yet, so there is nothing to restore.".into());
        }
        let sample: Vec<Sample> = picked.into_iter().map(|(nas, r)| Sample { nas, size: r.size, mtime: r.mtime, hash: r.hash }).collect();
        let (cancel, done, run) = {
            let mut a = self.restore_tests.active.lock().unwrap();
            if a.is_some() {
                return Ok(TestStart::Busy);
            }
            let run = store.begin_restore_test(id, now_ts().as_second(), trigger.as_str()).map_err(es)?;
            let (cancel, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
            *a = Some(Active { job_id: id, id: run, cancel: cancel.clone(), done: done.clone(), total: sample.len() as u64 });
            (cancel, done, run)
        };
        let me = self.clone();
        let work = move || {
            let _awake = crate::platform::AwakeGuard::new();
            let conn = me.connector_for(&job);
            // Beside Backer's own state, not in the shared temp folder: private to this user, and inside the store
            // edition's sandbox. Removed when the test ends.
            let scratch = me.restore_test_scratch().join(format!("{}-{run}", job.id));
            let res = backer_restore::test_sample(&*conn, &sample, &scratch, &cancel, &|n| done.store(n, Ordering::Relaxed));
            let (status, report, message) = match res {
                Ok(r) => {
                    let r = leave_out_replaced(&me, &job, &sample, r);
                    let st = if r.cancelled { VerifyStatus::Cancelled } else if r.failed_total > 0 { VerifyStatus::Problems } else { VerifyStatus::Ok };
                    (st, r, None)
                }
                Err(e) => (VerifyStatus::Failed, RestoreTestReport { sampled: sample.len() as u64, ..Default::default() }, Some(e.to_string())),
            };
            if let Ok(store) = me.store() {
                let _ = store.finish_restore_test(run, now_ts().as_second(), status, &report, message.as_deref());
                let _ = store.prune_restore_tests(KEEP_TESTS);
            }
            if let Some((title, body)) = notice(&job, status, &report, message.as_deref()) {
                me.notifier.notify(&title, &body);
            }
            let _ = std::fs::remove_dir(me.restore_test_scratch());
            *me.restore_tests.active.lock().unwrap() = None;
        };
        if self.sync_runs {
            work();
        } else {
            std::thread::spawn(work);
        }
        Ok(TestStart::Started)
    }

    /// Where restore tests put their sample while they check it.
    pub fn restore_test_scratch(&self) -> std::path::PathBuf {
        self.db_path.with_file_name("restore-test")
    }

    /// Progress of the restore test in progress, if any.
    pub fn restore_test_status(&self) -> Value {
        match &*self.restore_tests.active.lock().unwrap() {
            Some(a) => json!({"running": true, "job_id": a.job_id, "id": a.id, "done": a.done.load(Ordering::Relaxed), "total": a.total}),
            None => json!({"running": false}),
        }
    }

    pub fn cancel_restore_test(&self) -> bool {
        match &*self.restore_tests.active.lock().unwrap() {
            Some(a) => {
                a.cancel.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    pub fn list_restore_tests(&self, id: JobId, limit: u32) -> std::result::Result<Value, String> {
        let store = self.store().map_err(es)?;
        self.require_job(&store, id)?;
        serde_json::to_value(store.list_restore_tests(id, limit.clamp(1, KEEP_TESTS)).map_err(es)?).map_err(|e| e.to_string())
    }

    /// Sets how often the job's restore is tested. `Manual` turns it off.
    pub fn set_restore_test_schedule(&self, id: JobId, s: Schedule) -> std::result::Result<Value, String> {
        let store = self.store().map_err(es)?;
        let job = self.require_job(&store, id)?;
        check_schedule(&job, &s)?;
        store.set_restore_test_schedule(id, &s).map_err(es)?;
        self.restore_test_json(&store, &job).map_err(es)
    }

    /// What the app shows for a job: how often its restore is tested, when next, and how the last test went.
    pub(crate) fn restore_test_json(&self, store: &backer_store::Store, job: &Job) -> Result<Value> {
        let schedule = store.restore_test_schedule(job.id)?;
        let last_start = store.last_restore_test_started(job.id)?.and_then(|s| Timestamp::from_second(s).ok());
        let next = backer_sched::next_run(&schedule, last_start, now_ts(), &self.tz).map(|t| t.as_second());
        let last = store.list_restore_tests(job.id, 1)?.into_iter().next();
        let running = matches!(&*self.restore_tests.active.lock().unwrap(), Some(a) if a.job_id == job.id);
        Ok(json!({"schedule": schedule, "next": next, "last": last, "running": running}))
    }

    /// Starts every restore test that is due. Called from the scheduler tick; read-only on the NAS, so it also runs
    /// after the trial ends.
    pub(crate) fn restore_test_tick(self: &Arc<Self>, now: Timestamp) -> Result<()> {
        let store = self.store()?;
        for job in store.list_jobs()? {
            let schedule = store.restore_test_schedule(job.id)?;
            if schedule == Schedule::Manual || store.count_files(job.id)? == 0 {
                self.restore_tests.pending.lock().unwrap().remove(&job.id);
                continue;
            }
            let last = store.last_restore_test_started(job.id)?.and_then(|s| Timestamp::from_second(s).ok());
            let mut as_job = job.clone();
            as_job.schedule = schedule;
            let waiting = self.restore_tests.pending.lock().unwrap().contains(&job.id);
            if waiting || backer_sched::is_due(&as_job, last, now, &self.tz) {
                let busy = matches!(self.start_restore_test(job.id, Trigger::Schedule), Ok(TestStart::Busy));
                let mut pending = self.restore_tests.pending.lock().unwrap();
                if busy { pending.insert(job.id); } else { pending.remove(&job.id); }
            }
        }
        Ok(())
    }
}

/// A file backed up again while the test ran was replaced on the NAS, so a mismatch says nothing about the restore.
/// Those are left out of the result and counted separately.
fn leave_out_replaced(me: &Agent, job: &Job, sample: &[Sample], mut r: RestoreTestReport) -> RestoreTestReport {
    let Ok(store) = me.store() else { return r };
    let before = r.failed.len();
    r.failed.retain(|(nas, _)| {
        let then = sample.iter().find(|s| &s.nas == nas).map(|s| s.hash.as_str());
        let now = store.get_file(job.id, nas).ok().flatten().map(|f| f.hash);
        now.as_deref() == then
    });
    let gone = (before - r.failed.len()) as u64;
    r.failed_total -= gone;
    r.sampled -= gone;
    r.restored -= gone;
    r.replaced_meanwhile = gone;
    r
}

/// The notification for a finished test. A pass is not announced (the weekly report covers it); a stopped test is not either.
fn notice(job: &Job, status: VerifyStatus, r: &RestoreTestReport, message: Option<&str>) -> Option<(String, String)> {
    match status {
        VerifyStatus::Problems => Some((
            format!("Restore test found problems with {}", job.name),
            format!("{} of {} files could not be restored intact from your NAS. Open Backer to see which.", r.failed_total, r.restored),
        )),
        VerifyStatus::Failed => Some((format!("Backer could not test restoring {}", job.name), message.unwrap_or("Open Backer to see what went wrong.").to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_backed_up_again_during_the_test_is_left_out_not_failed() {
        let t = tempfile::tempdir().unwrap();
        let agent = Agent::new_sync(t.path().join("db.sqlite"), jiff::tz::TimeZone::UTC).unwrap();
        let store = agent.store().unwrap();
        let mut job = Job { id: 0, name: "j".into(), folders: vec![FolderPair { source: std::env::temp_dir().join("s").to_string_lossy().into(), dest: "d".into() }], dest_root: std::env::temp_dir().join("n").to_string_lossy().into(), schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
        store.save_job(&mut job).unwrap();
        let rec = |h: &str| backer_store::FileRec { size: 1, mtime: 1, hash: h.into() };
        store.upsert_file(job.id, "d/replaced", &rec("new"), 2).unwrap();
        store.upsert_file(job.id, "d/damaged", &rec("same"), 1).unwrap();
        let s = |p: &str, h: &str| Sample { nas: p.into(), size: 1, mtime: 1, hash: h.into() };
        let sample = [s("d/replaced", "old"), s("d/damaged", "same"), s("d/fine", "x")];
        let r = RestoreTestReport { sampled: 3, restored: 3, passed: 1, failed_total: 2, failed: vec![("d/replaced".into(), "differs".into()), ("d/damaged".into(), "differs".into())], ..Default::default() };
        let r = leave_out_replaced(&agent, &job, &sample, r);
        assert_eq!((r.sampled, r.restored, r.passed, r.failed_total, r.replaced_meanwhile), (2, 2, 1, 1, 1));
        assert_eq!(r.failed[0].0, "d/damaged");
    }

    #[test]
    fn only_problems_and_failures_are_announced() {
        let job = Job { id: 1, name: "Photos".into(), folders: vec![], dest_root: "/n".into(), schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
        let r = RestoreTestReport { sampled: 50, restored: 50, passed: 48, failed_total: 2, ..Default::default() };
        assert_eq!(notice(&job, VerifyStatus::Ok, &r, None), None);
        assert_eq!(notice(&job, VerifyStatus::Cancelled, &r, None), None);
        let (t, b) = notice(&job, VerifyStatus::Problems, &r, None).unwrap();
        assert_eq!(t, "Restore test found problems with Photos");
        assert!(b.starts_with("2 of 50 files"), "{b}");
        assert!(notice(&job, VerifyStatus::Failed, &r, Some("NAS away")).unwrap().1.contains("NAS away"));
    }
}
