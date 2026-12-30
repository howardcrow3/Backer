//! The background agent: owns schedules, runs jobs, serves the app (ui.sock) and assistants (mcp.sock).
pub mod approvals;
pub mod bookmarks;
pub mod bridge;
pub mod db_backup;
pub mod health;
pub mod integrity;
pub mod ipc;
pub mod licensing;
pub mod machine;
#[cfg(all(feature = "mas", target_os = "macos"))]
pub mod native;
pub mod nas;
pub mod notify;
pub mod restore;
pub mod restore_test;
pub mod retry;
pub mod secrets;
pub mod server;
pub mod service;
pub mod stall;
pub mod svclog;
pub mod platform;
pub mod watch;

use jiff::{tz::TimeZone, Timestamp};
use backer_connector::{hostkeys::HostKeys, Access, Destination, Nas};
use backer_core::*;
use backer_engine::{run_job_as, verify_job};
use backer_mcp::Control;
use backer_store::Store;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const MAX_CONCURRENT: usize = 2;
/// Runs whose per-file log is kept for each job. Older runs keep their summary but lose the file rows.
pub const KEEP_LOG_RUNS: u32 = 30;
/// A watched job whose run failed waits this long before the next try.
pub const WATCH_RETRY_SECS: i64 = 15 * 60;

#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    Started,
    Queued,
    AlreadyRunning,
}

/// A backup in progress: how to stop it, and how far it has got (for the stall watchdog).
struct ActiveRun {
    cancel: Arc<AtomicBool>,
    watch: Arc<stall::Watch>,
    name: String,
    on_change: bool,
}

#[derive(Default)]
struct Running {
    active: HashMap<JobId, ActiveRun>,
    queue: VecDeque<(JobId, Trigger)>,
}

pub struct Agent {
    db_path: PathBuf,
    tz: TimeZone,
    state: Mutex<Running>,
    pub approvals: approvals::Approvals,
    /// Test hook: run synchronously instead of on a thread.
    sync_runs: bool,
    /// Set when the tray asks the agent to stop; the main loop then exits.
    quit: AtomicBool,
    /// A job set-up an assistant asked for (suggested name). The user completes or dismisses it in the app.
    new_job_request: Mutex<Option<String>>,
    pub licensing: licensing::Licensing,
    restores: restore::Restores,
    integrity: integrity::Integrity,
    restore_tests: restore_test::RestoreTests,
    /// FR-18: how long to wait for an unreachable NAS before a run is marked failed.
    retry: retry::RetryPolicy,
    notifier: Arc<dyn notify::Notifier>,
    /// NAS passwords and keys (the OS credential store).
    pub secrets: Box<dyn secrets::SecretStore>,
    /// SFTP host keys pinned on first connect.
    pub host_keys: HostKeys,
    /// Jobs whose folders changed since their last run ("back up when files change").
    changes: watch::Tracker,
    watchers: Mutex<HashMap<JobId, watch::Watch>>,
    /// Test hook: hands out the connector for a destination instead of the real one.
    test_connector: Mutex<Option<TestConnector>>,
}

type TestConnector = Box<dyn Fn(&str) -> Option<Box<dyn Nas>> + Send + Sync>;

pub fn now_ts() -> Timestamp {
    Timestamp::now()
}

impl Agent {
    pub fn new(db_path: PathBuf, tz: TimeZone) -> Result<Arc<Self>> {
        Self::new_with_notifier(db_path, tz, Arc::new(notify::SystemNotifier))
    }
    pub fn new_with_notifier(db_path: PathBuf, tz: TimeZone, notifier: Arc<dyn notify::Notifier>) -> Result<Arc<Self>> {
        RUNNING_EXE.get_or_init(running_exe);
        let license_path = db_path.with_file_name("license.json");
        let approvals = approvals::Approvals::load(db_path.with_file_name("mcp-clients.json"));
        let host_keys = HostKeys::new(db_path.with_file_name("host-keys.json"));
        let a = Arc::new(Self { db_path, tz, state: Mutex::new(Running::default()), approvals, sync_runs: false, quit: AtomicBool::new(false), new_job_request: Mutex::new(None), licensing: licensing::Licensing::load(license_path, now_ts().as_second()), secrets: secrets::os_store(), host_keys, retry: retry::RetryPolicy::default(), notifier, restores: Default::default(), integrity: Default::default(), restore_tests: Default::default(), changes: Default::default(), watchers: Default::default(), test_connector: Default::default() });
        a.store()?.recover_interrupted(now_ts().as_second())?;
        a.store()?.recover_interrupted_verifications(now_ts().as_second())?;
        a.store()?.recover_interrupted_restore_tests(now_ts().as_second())?;
        Ok(a)
    }
    /// Test agent: runs synchronously, retries without waiting, shows no notifications.
    #[doc(hidden)]
    pub fn new_sync(db_path: PathBuf, tz: TimeZone) -> Result<Arc<Self>> {
        Self::new_sync_with(db_path, tz, retry::RetryPolicy { retries: 3, delay: std::time::Duration::ZERO }, Arc::new(notify::NullNotifier))
    }
    #[doc(hidden)]
    pub fn new_sync_with(db_path: PathBuf, tz: TimeZone, retry: retry::RetryPolicy, notifier: Arc<dyn notify::Notifier>) -> Result<Arc<Self>> {
        Self::new_test(db_path, tz, retry, notifier, true)
    }
    /// Test agent whose backups run on their own threads, as in the real agent.
    #[doc(hidden)]
    pub fn new_threaded_with(db_path: PathBuf, tz: TimeZone, retry: retry::RetryPolicy, notifier: Arc<dyn notify::Notifier>) -> Result<Arc<Self>> {
        Self::new_test(db_path, tz, retry, notifier, false)
    }
    fn new_test(db_path: PathBuf, tz: TimeZone, retry: retry::RetryPolicy, notifier: Arc<dyn notify::Notifier>, sync_runs: bool) -> Result<Arc<Self>> {
        let license_path = db_path.with_file_name("license.json");
        let approvals = approvals::Approvals::load(db_path.with_file_name("mcp-clients.json"));
        let host_keys = HostKeys::new(db_path.with_file_name("host-keys.json"));
        let a = Arc::new(Self { db_path, tz, state: Mutex::new(Running::default()), approvals, sync_runs, quit: AtomicBool::new(false), new_job_request: Mutex::new(None), licensing: licensing::Licensing::load(license_path, now_ts().as_second()), secrets: Box::new(secrets::MemorySecrets::default()), host_keys, retry, notifier, restores: Default::default(), integrity: Default::default(), restore_tests: Default::default(), changes: Default::default(), watchers: Default::default(), test_connector: Default::default() });
        a.store()?;
        Ok(a)
    }

    /// Each caller gets its own connection (WAL mode); SQLite serialises writers.
    pub fn store(&self) -> Result<Store> {
        Store::open(&self.db_path)
    }

    /// The connector for a job's destination, with its password and pinned host key. Never fails:
    /// a destination that cannot be used reports why when the run checks it.
    pub fn connector_for(&self, job: &Job) -> Box<dyn Nas> {
        self.open_dest(&job.dest_root)
    }

    /// Open a destination (mounted path or NAS URL) with what the OS stores for it.
    pub fn open_dest(&self, dest_root: &str) -> Box<dyn Nas> {
        if let Some(c) = self.test_connector.lock().unwrap().as_ref().and_then(|f| f(dest_root)) {
            return c;
        }
        match Destination::parse(dest_root) {
            Ok(d) => backer_connector::open(&d, self.access_for(&d)),
            Err(_) => backer_connector::open_url(dest_root, Access::default()),
        }
    }

    /// Test hook: use `f`'s connector for a destination whenever it returns one.
    #[doc(hidden)]
    pub fn set_test_connector(&self, f: impl Fn(&str) -> Option<Box<dyn Nas>> + Send + Sync + 'static) {
        *self.test_connector.lock().unwrap() = Some(Box::new(f));
    }

    pub fn access_for(&self, d: &Destination) -> Access {
        Access {
            secret: d.credential_key().and_then(|k| self.secrets.get(&k)),
            host_key: d.host_key_id().and_then(|k| self.host_keys.get(&k)),
        }
    }

    pub fn start_job(self: &Arc<Self>, id: JobId) -> Result<Start> {
        self.start_job_as(id, Trigger::Manual)
    }

    pub fn start_job_as(self: &Arc<Self>, id: JobId, trigger: Trigger) -> Result<Start> {
        let job = self.store()?.get_job(id)?.ok_or_else(|| Error::Invalid(format!("no job {id}")))?;
        if !self.licensing.may_back_up(now_ts().as_second()) {
            return Err(Error::Invalid(licensing::TRIAL_ENDED.into()));
        }
        // Don't back up a folder while files are being restored into it; a scheduled run waits for the next tick.
        if self.restoring(id) {
            if trigger == Trigger::Schedule {
                return Ok(Start::AlreadyRunning);
            }
            return Err(Error::Invalid("Backer is restoring files for this job. Back up again when the restore has finished.".into()));
        }
        let (cancel, watch) = {
            let mut st = self.state.lock().unwrap();
            if st.active.contains_key(&id) || st.queue.iter().any(|(j, _)| *j == id) {
                return Ok(Start::AlreadyRunning);
            }
            if st.active.len() >= MAX_CONCURRENT {
                st.queue.push_back((id, trigger));
                return Ok(Start::Queued);
            }
            let c = Arc::new(AtomicBool::new(false));
            let w = Arc::new(stall::Watch::default());
            st.active.insert(id, ActiveRun { cancel: c.clone(), watch: w.clone(), name: job.name.clone(), on_change: matches!(job.schedule, Schedule::OnChange { .. }) });
            (c, w)
        };
        self.spawn_run(job, cancel, watch, trigger);
        Ok(Start::Started)
    }

    fn spawn_run(self: &Arc<Self>, job: Job, cancel: Arc<AtomicBool>, watch: Arc<stall::Watch>, trigger: Trigger) {
        let me = self.clone();
        let work = move || {
            let _awake = platform::AwakeGuard::new();
            // Bytes moving inside a long copy count as progress too.
            backer_connector::heartbeat::install(Some(watch.clock.clone()));
            if let Ok(store) = me.store() {
                let conn = me.connector_for(&job);
                // FR-18: wait out a NAS that is briefly away. The engine then records the run as usual,
                // including a failed run if the NAS never came back.
                let reach = retry::wait_until_reachable(&*conn, &me.retry, &cancel);
                let run = run_job_as(&store, &*conn, &job, now_ts().as_second(), &cancel, &*watch, trigger);
                let _ = store.prune_logs(KEEP_LOG_RUNS);
                // The watchdog already ended this run, told the person and freed its slot.
                let stalled = watch.stalled.load(Ordering::SeqCst);
                // A watched job whose run failed (NAS away) must not lose its pending changes: try again later.
                if !stalled && matches!(job.schedule, Schedule::OnChange { .. }) && run.as_ref().map(|r| r.status == RunStatus::Failed).unwrap_or(true) {
                    me.changes.lock().unwrap().retry_later(job.id, now_ts().as_second(), WATCH_RETRY_SECS);
                }
                if let Some((title, body)) = failure_notice(&job, &reach, run.as_ref().ok(), &me.retry).filter(|_| !stalled) {
                    me.notifier.notify(&title, &body);
                }
            }
            backer_connector::heartbeat::install(None);
            let next = {
                let mut st = me.state.lock().unwrap();
                // Decided under the lock, so the watchdog and this thread never both free the slot.
                if watch.stalled.load(Ordering::SeqCst) {
                    None
                } else {
                    st.active.remove(&job.id);
                    st.queue.pop_front()
                }
            };
            if let Some((n, t)) = next {
                let _ = me.start_job_as(n, t);
            }
        };
        if self.sync_runs {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    /// Stop for good: cancel every running backup (files already copied stay valid) and tell the main loop to exit.
    pub fn request_quit(&self) {
        self.quit.store(true, Ordering::SeqCst);
        for a in self.state.lock().unwrap().active.values() {
            a.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn quit_requested(&self) -> bool {
        self.quit.load(Ordering::SeqCst)
    }

    pub fn cancel_job(&self, id: JobId) -> bool {
        let mut st = self.state.lock().unwrap();
        st.queue.retain(|(j, _)| *j != id);
        match st.active.get(&id) {
            Some(a) => {
                a.cancel.store(true, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Issue 62: ends every backup that has made no progress for [`stall::STALL_SECS`]. The run is recorded as
    /// failed ("Stalled: ..."), with a log row saying where it stopped, the person is notified, and its slot goes to
    /// the next queued backup. The stuck thread is told to stop; if it ever comes back, it changes nothing.
    /// Called from every scheduler tick. Returns the jobs it ended.
    pub fn check_stalls(self: &Arc<Self>, now: i64) -> Vec<JobId> {
        let mut ended = vec![];
        let mut notes = vec![];
        let mut next = vec![];
        {
            let Ok(store) = self.store() else { return ended };
            let mut st = self.state.lock().unwrap();
            let stuck: Vec<(JobId, i64)> = st.active.iter().filter_map(|(id, a)| a.watch.stalled_run(now).map(|r| (*id, r))).collect();
            for (id, run) in stuck {
                let a = &st.active[&id];
                let idle = now - a.watch.clock.load(Ordering::Relaxed);
                let place = a.watch.place();
                let (message, detail) = stall::describe(&place, idle);
                // False when the run finished in the meantime: then it was not stuck after all.
                if !store.mark_stalled(run, now, &a.watch.stats(), &message, &place.1, &detail).unwrap_or(false) {
                    continue;
                }
                a.watch.stalled.store(true, Ordering::SeqCst);
                a.cancel.store(true, Ordering::SeqCst);
                notes.push(stall::notice(&a.name, &place, idle));
                if a.on_change {
                    self.changes.lock().unwrap().retry_later(id, now, WATCH_RETRY_SECS);
                }
                st.active.remove(&id);
                ended.push(id);
                if let Some(n) = st.queue.pop_front() {
                    next.push(n);
                }
            }
        }
        for (title, body) in notes {
            self.notifier.notify(&title, &body);
        }
        for (n, t) in next {
            let _ = self.start_job_as(n, t);
        }
        ended
    }

    pub fn is_running(&self, id: JobId) -> bool {
        self.state.lock().unwrap().active.contains_key(&id)
    }

    /// Called every 30 s and after wake. Starts every due job.
    pub fn tick(self: &Arc<Self>, now: Timestamp) -> Result<Vec<JobId>> {
        // Before the licence gate: an expired licence is one way a schedule fails silently.
        let _ = self.check_missed_backups(now.as_second());
        // A stuck backup is ended whatever the licence state, so its slot and the person are not left waiting.
        self.check_stalls(now.as_second());
        // Backer's own state database, on its own schedule. Runs in every licence state.
        let _ = self.db_backup_tick(now);
        // Checking the NAS copies only reads, so it keeps going after the trial ends.
        self.verify_tick(now)?;
        // So is the restore test.
        self.restore_test_tick(now)?;
        // The weekly report, in every licence state: after the trial, jobs falling behind is exactly what it reports.
        let _ = self.health_tick(now);
        if !self.licensing.may_back_up(now.as_second()) {
            return Ok(vec![]);
        }
        let store = self.store()?;
        let mut started = vec![];
        let jobs = store.list_jobs()?;
        self.sync_watchers(&jobs, now);
        for job in jobs {
            let last = store.last_run_started(job.id)?.and_then(|s| Timestamp::from_second(s).ok());
            // "Back up when files change": the watcher marks the job, a quiet period passes, then it runs.
            let by_change = match job.schedule {
                Schedule::OnChange { quiet_secs } if !job.paused => {
                    // A folder that could not be watched is rescanned every 15 minutes instead.
                    if self.watchers.lock().unwrap().get(&job.id).map(|w| w.degraded).unwrap_or(false)
                        && last.map(|l| now.duration_since(l).as_secs() >= WATCH_RETRY_SECS).unwrap_or(true)
                    {
                        // Only start the quiet window once; marking every tick would keep pushing it out.
                        let mut ch = self.changes.lock().unwrap();
                        if !ch.is_pending(job.id) {
                            ch.mark(job.id, now.as_second());
                        }
                    }
                    self.changes.lock().unwrap().take_due(job.id, now.as_second(), quiet_secs)
                }
                _ => false,
            };
            if by_change || backer_sched::is_due(&job, last, now, &self.tz) {
                // This run's scan covers everything reported so far. Forget before starting: a run that fails at once
                // records its own retry, which must not be wiped afterwards.
                let was_pending = {
                    let mut ch = self.changes.lock().unwrap();
                    let p = by_change || ch.is_pending(job.id);
                    ch.forget(job.id);
                    p
                };
                match self.start_job_as(job.id, Trigger::Schedule) {
                    Ok(Start::AlreadyRunning) => {
                        if was_pending {
                            self.changes.lock().unwrap().mark(job.id, now.as_second());
                        }
                    }
                    Ok(_) => started.push(job.id),
                    Err(e) => {
                        if was_pending {
                            self.changes.lock().unwrap().mark(job.id, now.as_second());
                        }
                        return Err(e);
                    }
                }
            }
        }
        Ok(started)
    }

    /// Keeps one set of file watchers per watched job: starts them for new or edited jobs, drops them for the rest.
    fn sync_watchers(&self, jobs: &[Job], now: Timestamp) {
        let mut ws = self.watchers.lock().unwrap();
        let wanted = |j: &&Job| matches!(j.schedule, Schedule::OnChange { .. }) && !j.paused;
        let keep: Vec<JobId> = jobs.iter().filter(wanted).map(|j| j.id).collect();
        let gone: Vec<JobId> = ws.keys().filter(|id| !keep.contains(id)).copied().collect();
        for id in gone {
            ws.remove(&id);
            self.changes.lock().unwrap().forget(id);
        }
        for job in jobs.iter().filter(wanted) {
            if !ws.get(&job.id).map(|w| w.matches(job)).unwrap_or(false) {
                ws.insert(job.id, watch::Watch::start(job, &self.changes, now));
            }
        }
    }

    /// Test hook: pretend a watched job's folder changed at `now`.
    #[doc(hidden)]
    pub fn note_change(&self, id: JobId, now: Timestamp) {
        self.changes.lock().unwrap().mark(id, now.as_second());
    }

    /// Test hook: has a watched job's folder changed since its last run started?
    #[doc(hidden)]
    pub fn change_pending(&self, id: JobId) -> bool {
        self.changes.lock().unwrap().is_pending(id)
    }

    /// Raises a notification for each job that has gone `alert_after_days` without a successful backup.
    /// Repeats at most once a day until the job succeeds again. Best effort.
    pub fn check_missed_backups(&self, now: i64) -> Result<()> {
        let store = self.store()?;
        for job in store.list_jobs()? {
            let Some(days) = job.alert_after_days.filter(|d| *d > 0) else { continue };
            if job.paused {
                // A paused job is not missing backups. Remember when it was last paused, so that after it is
                // resumed the clock counts from then rather than from a success weeks before the pause.
                store.set_last_paused(job.id, now)?;
            }
            let reference = store.last_success(job.id)?.or(store.first_run_started(job.id)?);
            let reference = match (reference, store.last_paused(job.id)?) {
                (Some(r), Some(p)) => Some(r.max(p)),
                (r, _) => r,
            };
            let overdue = !job.paused && missed_since(reference, now, days);
            match overdue {
                false => {
                    if store.missed_alert_at(job.id)?.is_some() {
                        store.set_missed_alert(job.id, None)?;
                    }
                }
                true => {
                    if store.missed_alert_at(job.id)?.is_some_and(|t| now - t < DAY_SECS) {
                        continue;
                    }
                    let (title, body) = missed_notice(&job, store.last_success(job.id)?, now, days);
                    self.notifier.notify(&title, &body);
                    store.set_missed_alert(job.id, Some(now))?;
                }
            }
        }
        Ok(())
    }

    fn job_json(&self, store: &Store, job: &Job) -> Result<Value> {
        let last = store.last_run_started(job.id)?;
        let last_ts = last.and_then(|s| Timestamp::from_second(s).ok());
        let next = backer_sched::next_run(&job.schedule, last_ts, now_ts(), &self.tz).map(|t| t.as_second());
        let last_run = store.list_runs(job.id, 1)?.into_iter().next();
        Ok(json!({
            "job": job, "running": self.is_running(job.id), "next_run": next, "last_run": last_run,
            "pending_deleted": store.list_deleted(Some(job.id))?.len(),
            "integrity": self.integrity_json(store, job)?,
            "restore_test": self.restore_test_json(store, job)?,
        }))
    }

    /// Checks that every file the job backs up is on the NAS with the right size. Reads only; changes nothing.
    pub fn verify_job(&self, id: JobId) -> std::result::Result<Value, String> {
        let store = self.store().map_err(es)?;
        let job = self.require_job(&store, id)?;
        if self.is_running(id) {
            return Err("This job is backing up right now. Check it again when the backup has finished.".into());
        }
        let rep = verify_job(&store, &*self.connector_for(&job), &job, &AtomicBool::new(false)).map_err(es)?;
        serde_json::to_value(rep).map_err(|e| e.to_string())
    }

    /// Forgets a job and its history. Never touches the NAS or the source folders.
    /// `expected_name` is required from assistants so a wrong id cannot delete the wrong job.
    pub fn delete_job(&self, id: JobId, expected_name: Option<&str>) -> std::result::Result<Value, String> {
        let store = self.store().map_err(es)?;
        if let Some(job) = store.get_job(id).map_err(es)? {
            if let Some(n) = expected_name {
                if n != job.name {
                    return Err(format!("job {id} is named \"{}\", not \"{n}\". Nothing was deleted.", job.name));
                }
            }
            if self.is_running(id) {
                return Err("This job is running. Stop it first, then delete it.".into());
            }
            self.cancel_job(id); // drops it from the queue if it was waiting
            store.delete_job(id).map_err(es)?;
        } else if expected_name.is_some() {
            return Err(format!("no job {id}"));
        }
        Ok(json!({"deleted": true}))
    }

    pub(crate) fn require_job(&self, store: &Store, id: JobId) -> std::result::Result<Job, String> {
        store.get_job(id).map_err(|e| e.to_string())?.ok_or_else(|| format!("no job {id}"))
    }
}

const DAY_SECS: i64 = 86_400;

/// True when the job is overdue: its last success (or first attempt) is `days` or more in the past.
fn missed_since(reference: Option<i64>, now: i64, days: u32) -> bool {
    reference.is_some_and(|r| now - r >= i64::from(days) * DAY_SECS)
}

fn missed_notice(job: &Job, last_success: Option<i64>, now: i64, days: u32) -> (String, String) {
    let title = format!("\"{}\" has not backed up", job.name);
    let body = match last_success {
        Some(t) => format!("No successful backup in {} days (alert threshold: {days}). Open Backer to see what is wrong.", ((now - t) / DAY_SECS).max(i64::from(days))),
        None => format!("This job has never completed a successful backup and was first tried over {days} days ago. Open Backer to see what is wrong."),
    };
    (title, body)
}

/// Spec 8.3: a failed run raises a notification by default. A run the user stopped does not.
fn failure_notice(job: &Job, reach: &retry::Reach, run: Option<&RunSummary>, policy: &retry::RetryPolicy) -> Option<(String, String)> {
    if matches!(reach, retry::Reach::Cancelled) {
        return None;
    }
    let run = run?;
    if run.status != RunStatus::Failed {
        return None;
    }
    let title = format!("Backup of \"{}\" failed", job.name);
    let body = match reach {
        retry::Reach::Unreachable { .. } if policy.retries > 0 => format!(
            "Backer could not reach the NAS, even after trying {} more times over {}. It will try again at the next scheduled backup.",
            policy.retries,
            retry::describe(policy.total_wait())
        ),
        retry::Reach::Unreachable { .. } => "Backer could not reach the NAS. It will try again at the next scheduled backup.".to_string(),
        _ => run.message.clone().unwrap_or_else(|| "Open Backer to see what went wrong.".into()),
    };
    Some((title, body))
}

pub(crate) fn es(e: Error) -> String {
    e.to_string()
}

/// What assistants may do. Wired to the same agent as the app but through the narrow trait.
/// Newtype so the orphan rule allows implementing `Control`.
pub struct AgentControl(pub Arc<Agent>);

impl Control for AgentControl {
    fn list_jobs(&self) -> std::result::Result<Value, String> {
        let s = self.0.store().map_err(es)?;
        let v: std::result::Result<Vec<_>, _> = s.list_jobs().map_err(es)?.iter().map(|j| self.0.job_json(&s, j)).collect();
        Ok(Value::Array(v.map_err(es)?))
    }
    fn get_job(&self, id: JobId) -> std::result::Result<Value, String> {
        let s = self.0.store().map_err(es)?;
        let j = self.0.require_job(&s, id)?;
        self.0.job_json(&s, &j).map_err(es)
    }
    fn list_runs(&self, id: JobId, limit: u32) -> std::result::Result<Value, String> {
        serde_json::to_value(self.0.store().map_err(es)?.list_runs(id, limit).map_err(es)?).map_err(|e| e.to_string())
    }
    fn get_run_log(&self, run_id: i64, q: &LogQuery) -> std::result::Result<Value, String> {
        let page = self.0.store().map_err(es)?.run_log(run_id, q).map_err(es)?;
        serde_json::to_value(page).map_err(|e| e.to_string())
    }
    fn get_run_summary(&self, run_id: i64) -> std::result::Result<Value, String> {
        serde_json::to_value(self.0.store().map_err(es)?.run_report(run_id).map_err(es)?).map_err(|e| e.to_string())
    }
    fn test_connection(&self, id: JobId) -> std::result::Result<Value, String> {
        let s = self.0.store().map_err(es)?;
        let j = self.0.require_job(&s, id)?;
        Ok(match self.0.connector_for(&j).check_ready() {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        })
    }
    fn run_job(&self, id: JobId) -> std::result::Result<Value, String> {
        let r = self.0.start_job(id).map_err(es)?;
        Ok(json!({"result": format!("{r:?}").to_lowercase()}))
    }
    fn set_schedule(&self, id: JobId, schedule: Schedule) -> std::result::Result<Value, String> {
        let s = self.0.store().map_err(es)?;
        let mut j = self.0.require_job(&s, id)?;
        j.schedule = schedule;
        s.save_job(&mut j).map_err(es)?;
        Ok(json!({"ok": true}))
    }
    fn pause_job(&self, id: JobId) -> std::result::Result<Value, String> {
        set_paused(&self.0, id, true)
    }
    fn resume_job(&self, id: JobId) -> std::result::Result<Value, String> {
        set_paused(&self.0, id, false)
    }
    fn delete_job(&self, id: JobId, job_name: &str) -> std::result::Result<Value, String> {
        self.0.delete_job(id, Some(job_name))
    }
    fn create_job(&self, suggested_name: Option<&str>) -> std::result::Result<Value, String> {
        let mut slot = self.0.new_job_request.lock().unwrap();
        if slot.is_some() {
            return Err("A set-up request is already waiting for the user in Backer. Ask them to finish or dismiss it.".into());
        }
        *slot = Some(suggested_name.unwrap_or("").trim().chars().take(80).collect());
        Ok(json!({"status": "waiting_for_user", "message": "Backer is asking the user to choose the folders, NAS destination and schedule. Nothing has been created yet; check list_jobs later."}))
    }
    fn backup_health(&self) -> std::result::Result<Value, String> {
        serde_json::to_value(self.0.health_report(now_ts().as_second()).map_err(es)?).map_err(|e| e.to_string())
    }
}

fn set_paused(a: &Arc<Agent>, id: JobId, p: bool) -> std::result::Result<Value, String> {
    let s = a.store().map_err(es)?;
    let mut j = a.require_job(&s, id)?;
    let was_paused = j.paused;
    j.paused = p;
    s.save_job(&mut j).map_err(es)?;
    if was_paused || p {
        // Restart the missed-backup clock on resume (and note the pause straight away).
        s.set_last_paused(id, now_ts().as_second()).map_err(es)?;
    }
    Ok(json!({"ok": true}))
}

/// The program file this process was started from, and its modification time then. Captured once at start, so a
/// copy replaced on disk later (a new version dragged over the old one) no longer matches.
static RUNNING_EXE: std::sync::OnceLock<Option<(PathBuf, std::time::SystemTime)>> = std::sync::OnceLock::new();

fn running_exe() -> Option<(PathBuf, std::time::SystemTime)> {
    let exe = std::env::current_exe().ok()?;
    file_identity(&exe)
}

fn file_identity(p: &Path) -> Option<(PathBuf, std::time::SystemTime)> {
    let p = p.canonicalize().ok()?;
    let modified = std::fs::metadata(&p).ok()?.modified().ok()?;
    Some((p, modified))
}

/// Is this agent process running the program file at `expected` as it is on disk now? The app asks at start and
/// restarts an agent left over from an older install, which would not know newer methods.
pub fn runs_program(running: Option<&(PathBuf, std::time::SystemTime)>, expected: &Path) -> bool {
    match (running, file_identity(expected)) {
        (Some(r), Some(e)) => *r == e,
        _ => false,
    }
}

/// Full API for the signed app (ui.sock). One JSON object in, one out.
/// Version, build and where this agent keeps its state.
pub fn agent_info(agent: &Agent) -> Value {
    json!({
        "version": env!("BACKER_VERSION"),
        "build": env!("BACKER_BUILD"),
        "commit": env!("BACKER_COMMIT"),
        "os": platform::os_version(),
        "arch": std::env::consts::ARCH,
        "data_dir": agent.db_path.parent().map(|d| d.display().to_string()).unwrap_or_default(),
        "exe": std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
        "pid": std::process::id(),
    })
}

pub fn handle_ui(agent: &Arc<Agent>, req: &Value) -> Value {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let p = req.get("params").cloned().unwrap_or(Value::Null);
    let id = p.get("job_id").and_then(Value::as_i64);
    let ctl = AgentControl(agent.clone());
    let res: std::result::Result<Value, String> = (|| {
        let need = || id.ok_or_else(|| "job_id required".to_string());
        match method {
            // Everything assistants can do, plus app-only calls.
            "list_jobs" => ctl.list_jobs(),
            "get_job" => ctl.get_job(need()?),
            "list_runs" => ctl.list_runs(need()?, p.get("limit").and_then(Value::as_u64).unwrap_or(20) as u32),
            "get_run_log" => ctl.get_run_log(p.get("run_id").and_then(Value::as_i64).ok_or("run_id required")?, &backer_mcp::log_query(&p, 200)),
            "get_run_summary" => ctl.get_run_summary(p.get("run_id").and_then(Value::as_i64).ok_or("run_id required")?),
            "test_connection" => ctl.test_connection(need()?),
            "run_job" => ctl.run_job(need()?),
            "pause_job" => ctl.pause_job(need()?),
            "resume_job" => ctl.resume_job(need()?),
            "delete_job" => agent.delete_job(need()?, None),
            "license_status" => Ok(agent.licensing.json(now_ts().as_second())),
            "set_license_key" => agent.licensing.set_key(p.get("key").and_then(Value::as_str).unwrap_or(""), now_ts().as_second()).map(|_| agent.licensing.json(now_ts().as_second())),
            "deactivate_license" => agent.licensing.deactivate(now_ts().as_second()).map(|_| agent.licensing.json(now_ts().as_second())),
            "retry_activation" => agent.licensing.retry(now_ts().as_second()).map(|_| agent.licensing.json(now_ts().as_second())),
            "verify_job" => agent.verify_job(need()?),
            "start_verification" => agent.start_verification(need()?, Trigger::Manual).map(|s| json!({"started": s == integrity::VerifyStart::Started})),
            "verification_status" => Ok(agent.verification_status()),
            "cancel_verification" => Ok(json!({"cancelled": agent.cancel_verification()})),
            "list_verifications" => agent.list_verifications(need()?, p.get("limit").and_then(Value::as_u64).unwrap_or(10) as u32),
            "start_restore_test" => agent.start_restore_test(need()?, Trigger::Manual).map(|s| json!({"started": s == restore_test::TestStart::Started})),
            "restore_test_status" => Ok(agent.restore_test_status()),
            "cancel_restore_test" => Ok(json!({"cancelled": agent.cancel_restore_test()})),
            "list_restore_tests" => agent.list_restore_tests(need()?, p.get("limit").and_then(Value::as_u64).unwrap_or(10) as u32),
            "set_restore_test_schedule" => serde_json::from_value::<Schedule>(p.get("schedule").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bad schedule: {e}")).and_then(|s| agent.set_restore_test_schedule(need()?, s)),
            "health_report" => agent.health_json(now_ts().as_second()),
            "set_health_report" => agent.set_health_report_enabled(p.get("enabled").and_then(Value::as_bool).unwrap_or(true), now_ts().as_second()),
            "set_verify_schedule" => serde_json::from_value::<Schedule>(p.get("schedule").cloned().unwrap_or(Value::Null)).map_err(|e| format!("bad schedule: {e}")).and_then(|s| agent.set_verify_schedule(need()?, s)),
            // Settings, About: which agent the app is talking to, so a mismatched one (left over from an older install) shows.
            "agent_info" => Ok(agent_info(agent)),
            "db_backup_status" => Ok(agent.db_backup_status(now_ts())),
            "set_db_backup_settings" => agent.set_db_backup_settings(p.get("settings").cloned().unwrap_or(Value::Null), now_ts()),
            "db_back_up_now" => agent.db_back_up_now(now_ts()),
            "agent_matches" => {
                let exe = p.get("exe").and_then(Value::as_str).ok_or("exe required")?;
                Ok(json!({"current": runs_program(RUNNING_EXE.get_or_init(running_exe).as_ref(), Path::new(exe))}))
            }
            "new_job_request" => Ok(json!({"request": agent.new_job_request.lock().unwrap().clone()})),
            "dismiss_new_job_request" => { *agent.new_job_request.lock().unwrap() = None; Ok(json!({"ok": true})) }
            "cancel_job" => Ok(json!({"cancelled": agent.cancel_job(need()?)})),
            // Photos libraries in these folders (or this job's folders) whose originals are only in iCloud, so the
            // person hears about it before the first run. Runs here because the agent is the one that can read them.
            "check_photos" => {
                let folders: Vec<String> = match p.get("folders").and_then(Value::as_array) {
                    Some(list) => list.iter().filter_map(Value::as_str).map(str::to_string).collect(),
                    None => match id {
                        Some(j) => agent.store().map_err(es)?.get_job(j).map_err(es)?.ok_or("no such job")?.folders.into_iter().map(|f| f.source).collect(),
                        None => vec![],
                    },
                };
                serde_json::to_value(backer_engine::photos::check_folders(&folders)).map_err(|e| e.to_string())
            }
            "save_job" => {
                let mut job: Job = serde_json::from_value(p.get("job").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())?;
                Destination::parse(&job.dest_root).map_err(es)?;
                let store = agent.store().map_err(es)?;
                job.check_no_shared_folders(&store.list_jobs().map_err(es)?).map_err(es)?;
                let id = store.save_job(&mut job).map_err(es)?;
                *agent.new_job_request.lock().unwrap() = None; // the user has set up a job, so any waiting request is done
                Ok(json!({"job_id": id}))
            }
            // `path` is a mounted folder or a NAS URL (sftp://, smb://, nfs://).
            "check_destination" => {
                let root = p.get("path").and_then(Value::as_str).ok_or("path required")?;
                Ok(json!({"ready": agent.open_dest(root).check_ready().is_ok()}))
            }
            "init_destination" => {
                let root = p.get("path").and_then(Value::as_str).ok_or("path required")?;
                let c = agent.open_dest(root);
                c.reachable().map_err(|_| "not a folder".to_string())?;
                c.init_marker().map_err(es)?;
                Ok(json!({"ok": true}))
            }
            // Wizard, Review step: which of the new job's NAS folders already hold files, so the app can warn that
            // another computer or job may be backing up there. Reads only; a folder that can't be listed is left out.
            "dest_folders_in_use" => {
                let root = p.get("path").and_then(Value::as_str).ok_or("path required")?;
                let c = agent.open_dest(root);
                let folders = p.get("folders").and_then(Value::as_array).ok_or("folders required")?;
                Ok(Value::Array(folders.iter().filter_map(Value::as_str).filter_map(|f| {
                    let n = c.list_dir(f).ok()?.len();
                    (n > 0).then(|| json!({"dest": f, "items": n}))
                }).collect()))
            }
            // Restore (app only; assistants cannot write to this computer).
            "browse_backup" => agent.browse_backup(need()?, p.get("path").and_then(Value::as_str).unwrap_or("")),
            "plan_restore" => agent.plan_restore(need()?, &p),
            "start_restore" => agent.start_restore(p.get("plan_id").and_then(Value::as_u64).ok_or("plan_id required")?, p.get("replace").and_then(Value::as_bool).unwrap_or(false)),
            "restore_status" => Ok(agent.restore_status()),
            "cancel_restore" => Ok(json!({"cancelled": agent.cancel_restore()})),
            "dismiss_restore" => { agent.dismiss_restore(); Ok(json!({"ok": true})) }
            "list_deleted" => serde_json::to_value(agent.store().map_err(es)?.list_deleted(id).map_err(es)?).map_err(|e| e.to_string()),
            "keep_deleted" => {
                let s = agent.store().map_err(es)?;
                for path in paths(&p)? { s.keep_deleted(need()?, &path).map_err(es)?; }
                Ok(json!({"ok": true}))
            }
            "remove_deleted" => {
                let s = agent.store().map_err(es)?;
                let j = agent.require_job(&s, need()?)?;
                let r = backer_removal::remove_reviewed(&s, &*agent.connector_for(&j), j.id, &paths(&p)?).map_err(es)?;
                Ok(Value::Array(r.into_iter().map(|(path, o)| json!({"path": path, "outcome": format!("{o:?}")})).collect()))
            }
            m if m.starts_with("nas_") => nas::handle(agent, m, &p),
            _ => Err(format!("unknown method {method}")),
        }
    })();
    match res {
        Ok(v) => json!({"ok": true, "result": v}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

fn paths(p: &Value) -> std::result::Result<Vec<String>, String> {
    Ok(p.get("paths").and_then(Value::as_array).ok_or("paths required")?.iter().filter_map(|x| x.as_str().map(String::from)).collect())
}

#[cfg(test)]
mod exe_tests {
    use super::*;

    #[test]
    fn a_program_replaced_on_disk_no_longer_matches() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("backer-agent");
        std::fs::write(&f, b"old").unwrap();
        let running = file_identity(&f);
        assert!(runs_program(running.as_ref(), &f));
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::write(&f, b"new").unwrap();
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(later).unwrap();
        assert!(!runs_program(running.as_ref(), &f), "a newer copy dragged over the old one");
        assert!(!runs_program(running.as_ref(), &t.path().join("missing")));
        assert!(!runs_program(None, &f));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct T {
        _t: tempfile::TempDir,
        src: PathBuf,
        dst: PathBuf,
        agent: Arc<Agent>,
        id: JobId,
    }
    fn setup() -> T {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("nas"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        let agent = Agent::new_sync(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap()).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&agent, &json!({"method": m, "params": p}));
        assert_eq!(ui("check_destination", json!({"path": dst}))["result"]["ready"], false);
        assert_eq!(ui("init_destination", json!({"path": dst})) ["ok"], true);
        assert_eq!(ui("check_destination", json!({"path": dst}))["result"]["ready"], true);
        let job = Job { id: 0, name: "j".into(), folders: vec![FolderPair { source: src.to_string_lossy().into(), dest: "mac/src".into() }],
            dest_root: dst.to_string_lossy().into(), schedule: Schedule::Daily { hour: 2, minute: 0 }, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
        let id = ui("save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();
        T { _t: t, src, dst, agent, id }
    }

    #[test]
    fn run_then_delete_review_flow() {
        let t = setup();
        fs::write(t.src.join("a"), b"1").unwrap();
        fs::write(t.src.join("b"), b"2").unwrap();
        AgentControl(t.agent.clone()).run_job(t.id).unwrap();
        assert!(t.dst.join("mac/src/b").exists());
        fs::remove_file(t.src.join("b")).unwrap();
        AgentControl(t.agent.clone()).run_job(t.id).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&t.agent, &json!({"method": m, "params": p}));
        let del = ui("list_deleted", json!({"job_id": t.id}));
        assert_eq!(del["result"].as_array().unwrap().len(), 1);
        assert!(t.dst.join("mac/src/b").exists());
        let r = ui("remove_deleted", json!({"job_id": t.id, "paths": ["mac/src/b", "mac/src/a"]}));
        assert_eq!(r["result"][0]["outcome"], "Removed");
        assert_eq!(r["result"][1]["outcome"], "NotListed");
        assert!(!t.dst.join("mac/src/b").exists() && t.dst.join("mac/src/a").exists());
    }

    #[test]
    fn a_second_job_cannot_use_a_nas_folder_another_job_already_uses() {
        let t = setup();
        let ui = |m: &str, p: Value| handle_ui(&t.agent, &json!({"method": m, "params": p}));
        let mut other = t.agent.store().unwrap().get_job(t.id).unwrap().unwrap();
        other.id = 0;
        other.name = "other".into();
        other.folders[0].source = t.dst.parent().unwrap().join("elsewhere/src").to_string_lossy().into();
        for dest in ["mac/src", "MAC/Src", "mac/src/inner", "mac"] {
            other.folders[0].dest = dest.into();
            let r = ui("save_job", json!({"job": other}));
            assert_eq!(r["ok"], false, "{dest} overlaps mac/src");
            assert!(r["error"].as_str().unwrap().contains("already used by the job"), "{r}");
        }
        other.folders[0].dest = "mac/src2".into();
        assert_eq!(ui("save_job", json!({"job": other}))["ok"], true);
        // Editing the first job (same id) is not a clash with itself.
        let me = t.agent.store().unwrap().get_job(t.id).unwrap().unwrap();
        assert_eq!(ui("save_job", json!({"job": me}))["ok"], true);
    }

    #[test]
    fn the_wizard_is_told_which_nas_folders_already_hold_files() {
        let t = setup();
        let ui = |m: &str, p: Value| handle_ui(&t.agent, &json!({"method": m, "params": p}));
        fs::create_dir_all(t.dst.join("Documents")).unwrap();
        fs::write(t.dst.join("Documents/someone-elses.txt"), b"x").unwrap();
        fs::create_dir_all(t.dst.join("Empty")).unwrap();
        fs::write(t.dst.join("Empty/.backer-1-1.part"), b"x").unwrap(); // Backer's own temp files don't count
        let r = ui("dest_folders_in_use", json!({"path": t.dst, "folders": ["Documents", "Empty", "Missing"]}));
        assert_eq!(r["result"], json!([{"dest": "Documents", "items": 1}]));
    }

    #[test]
    fn run_summary_and_paged_log_are_served_to_the_app_and_assistants() {
        let t = setup();
        for i in 0..5 {
            fs::write(t.src.join(format!("f{i}.txt")), b"x").unwrap();
        }
        t.agent.start_job(t.id).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&t.agent, &json!({"method": m, "params": p}));
        let run = ui("list_runs", json!({"job_id": t.id}))["result"][0].clone();
        assert_eq!((run["stats"]["trigger"].as_str(), run["stats"]["new_files"].as_u64()), (Some("manual"), Some(5)));
        let rid = run["id"].as_i64().unwrap();
        let sum = ui("get_run_summary", json!({"run_id": rid}));
        assert_eq!(sum["result"]["run"]["stats"]["copied"], 5);
        assert_eq!(sum["result"]["folders"][0]["copied"], 5);
        assert_eq!(sum["result"]["counts"]["new"], 5);
        let page = ui("get_run_log", json!({"run_id": rid, "kind": "new", "limit": 2, "offset": 1}));
        assert_eq!((page["result"]["total"].as_u64(), page["result"]["rows"].as_array().unwrap().len()), (Some(5), 2));
        let found = ui("get_run_log", json!({"run_id": rid, "search": "f3"}));
        assert_eq!(found["result"]["total"], 1);
        assert_eq!(ui("get_run_summary", json!({"run_id": 9999}))["ok"], false);
    }

    #[test]
    fn scheduled_runs_are_recorded_as_scheduled() {
        let t = setup();
        fs::write(t.src.join("a"), b"1").unwrap();
        AgentControl(t.agent.clone()).set_schedule(t.id, Schedule::EveryHours { hours: 1 }).unwrap();
        assert_eq!(t.agent.tick(now_ts()).unwrap(), vec![t.id]);
        let runs = t.agent.store().unwrap().list_runs(t.id, 5).unwrap();
        assert_eq!(runs[0].stats.trigger, "schedule");
    }

    #[test]
    fn deleting_a_job_forgets_it_but_never_touches_the_nas() {
        let t = setup();
        fs::write(t.src.join("a"), b"1").unwrap();
        t.agent.start_job(t.id).unwrap();
        let on_nas = t.dst.join("mac/src/a");
        assert!(on_nas.exists());
        let r = handle_ui(&t.agent, &json!({"method":"delete_job","params":{"job_id": t.id}}));
        assert_eq!(r["ok"], true, "{r}");
        assert!(t.agent.store().unwrap().get_job(t.id).unwrap().is_none());
        assert_eq!(handle_ui(&t.agent, &json!({"method":"list_jobs"}))["result"].as_array().unwrap().len(), 0);
        assert!(on_nas.exists(), "the backed-up file must still be on the NAS");
        assert!(t.src.join("a").exists());
        // deleting again is a clear error, not a crash
        let again = handle_ui(&t.agent, &json!({"method":"delete_job","params":{"job_id": t.id}}));
        assert_eq!(again["ok"], true);
    }

    #[test]
    fn assistant_delete_needs_the_exact_name_and_never_touches_the_nas() {
        let t = setup();
        fs::write(t.src.join("a"), b"1").unwrap();
        t.agent.start_job(t.id).unwrap();
        let ctl = AgentControl(t.agent.clone());
        assert!(ctl.delete_job(t.id, "wrong name").unwrap_err().contains("Nothing was deleted"));
        assert!(t.agent.store().unwrap().get_job(t.id).unwrap().is_some());
        assert!(ctl.delete_job(9999, "j").is_err());
        ctl.delete_job(t.id, "j").unwrap();
        assert!(t.agent.store().unwrap().get_job(t.id).unwrap().is_none());
        assert!(t.dst.join("mac/src/a").exists(), "NAS file must remain");
    }

    #[test]
    fn assistant_create_job_only_leaves_a_request_for_the_user() {
        let t = setup();
        let ctl = AgentControl(t.agent.clone());
        let before = t.agent.store().unwrap().list_jobs().unwrap().len();
        assert_eq!(ctl.create_job(Some("Photos")).unwrap()["status"], "waiting_for_user");
        assert_eq!(t.agent.store().unwrap().list_jobs().unwrap().len(), before, "no job is created by the assistant");
        assert!(ctl.create_job(None).unwrap_err().contains("already waiting"));
        let r = handle_ui(&t.agent, &json!({"method":"new_job_request"}));
        assert_eq!(r["result"]["request"], "Photos");
        handle_ui(&t.agent, &json!({"method":"dismiss_new_job_request"}));
        assert!(handle_ui(&t.agent, &json!({"method":"new_job_request"}))["result"]["request"].is_null());
        // Saving a job in the app also clears a waiting request.
        ctl.create_job(None).unwrap();
        let job = t.agent.store().unwrap().get_job(t.id).unwrap().unwrap();
        handle_ui(&t.agent, &json!({"method":"save_job","params":{"job": job}}));
        assert!(handle_ui(&t.agent, &json!({"method":"new_job_request"}))["result"]["request"].is_null());
    }

    #[test]
    fn verify_finds_missing_files_and_run_with_skips_is_not_success() {
        let t = setup();
        fs::write(t.src.join("a"), b"1").unwrap();
        fs::write(t.src.join("b"), b"22").unwrap();
        t.agent.start_job(t.id).unwrap();
        let v = |id| handle_ui(&t.agent, &json!({"method":"verify_job","params":{"job_id": id}}))["result"].clone();
        let r = v(t.id);
        assert_eq!((r["checked"].as_u64(), r["ok"].as_u64(), r["missing_total"].as_u64()), (Some(2), Some(2), Some(0)));
        // A file that never reached the NAS is reported by name.
        fs::write(t.src.join("c"), b"333").unwrap();
        fs::remove_file(t.dst.join("mac/src/b")).unwrap();
        let r = v(t.id);
        assert_eq!((r["checked"].as_u64(), r["ok"].as_u64(), r["missing_total"].as_u64()), (Some(3), Some(1), Some(2)));
        assert!(r["missing"].as_array().unwrap().iter().any(|p| p.as_str().unwrap().ends_with('b')));
        // Verify never copies anything.
        assert!(!t.dst.join("mac/src/c").exists());
        // Changed since the backup is called that, not damage.
        fs::write(t.src.join("a"), b"1111").unwrap();
        let r = v(t.id);
        assert_eq!(r["changed_total"], 1);
        assert_eq!(r["wrong_size_total"], 0);
    }

    #[test]
    fn agent_info_reports_its_version_build_and_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let agent = Agent::new_sync(t.path().join("db.sqlite"), TimeZone::UTC).unwrap();
        let r = handle_ui(&agent, &json!({"method": "agent_info", "params": {}}));
        assert_eq!(r["ok"], true);
        let i = &r["result"];
        assert_eq!(i["version"], env!("BACKER_VERSION"));
        assert!(!i["version"].as_str().unwrap().is_empty());
        assert!(!i["build"].as_str().unwrap().is_empty());
        assert_eq!(i["data_dir"], t.path().display().to_string());
        assert!(!i["os"].as_str().unwrap().is_empty());
    }

    #[test]
    fn after_the_trial_backups_stop_but_reading_and_verify_keep_working() {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("nas"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a"), b"1").unwrap();
        // A trial that started 30 days ago.
        let started = now_ts().as_second() - 30 * 86_400;
        fs::write(t.path().join("license.json"), json!({"first_run": started, "last_seen": started, "key": null}).to_string()).unwrap();
        let agent = Agent::new_sync(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap()).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&agent, &json!({"method": m, "params": p}));
        assert_eq!(ui("license_status", json!({}))["result"]["state"], "expired");
        ui("init_destination", json!({"path": dst}));
        let job = Job { id: 0, name: "j".into(), folders: vec![FolderPair { source: src.to_string_lossy().into(), dest: "mac/src".into() }],
            dest_root: dst.to_string_lossy().into(), schedule: Schedule::Daily { hour: 2, minute: 0 }, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
        let id = ui("save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();
        // Starting is refused with a message people can act on, from the app and from an assistant alike.
        let msg = ui("run_job", json!({"job_id": id}))["error"].as_str().unwrap().to_string();
        assert!(msg.contains("trial has ended") && msg.contains("license key"), "{msg}");
        assert!(AgentControl(agent.clone()).run_job(id).unwrap_err().contains("trial has ended"));
        assert!(!dst.join("mac/src/a").exists());
        // The schedule starts nothing.
        assert!(agent.tick(now_ts() + jiff::SignedDuration::from_hours(48)).unwrap().is_empty());
        // Reading and checking still work.
        assert!(ui("list_jobs", json!({}))["result"].is_array());
        assert!(ui("verify_job", json!({"job_id": id}))["result"]["missing_total"].as_u64() == Some(1));
        // An invalid key is refused and the trial state is unchanged.
        assert!(ui("set_license_key", json!({"key": "BACKER-AAAAA-BBBBB"}))["error"].is_string());
        assert_eq!(ui("license_status", json!({}))["result"]["state"], "expired");
    }

    #[test]
    fn tick_runs_due_job_once_and_respects_pause() {
        let t = setup();
        let s = t.agent.store().unwrap();
        // Never ran; slot is 2:00 AM LA. 09:00:10Z is inside the first minute of the slot.
        let at: Timestamp = "2026-10-14T09:00:10Z".parse().unwrap();
        AgentControl(t.agent.clone()).pause_job(t.id).unwrap();
        assert!(t.agent.tick(at).unwrap().is_empty());
        AgentControl(t.agent.clone()).resume_job(t.id).unwrap();
        assert_eq!(t.agent.tick(at).unwrap(), vec![t.id]);
        assert_eq!(s.list_runs(t.id, 5).unwrap().len(), 1);
    }

    fn summary(status: RunStatus, message: Option<&str>) -> RunSummary {
        RunSummary { id: 1, job_id: 1, started: 0, finished: Some(1), status, stats: RunStats::default(), message: message.map(String::from) }
    }

    #[test]
    fn failure_notice_explains_an_unreachable_nas_and_skips_other_outcomes() {
        let t = setup();
        let job = t.agent.store().unwrap().get_job(t.id).unwrap().unwrap();
        let p = retry::RetryPolicy::default();
        let away = retry::Reach::Unreachable { error: "gone".into() };
        let (title, body) = failure_notice(&job, &away, Some(&summary(RunStatus::Failed, Some("gone"))), &p).unwrap();
        assert_eq!(title, "Backup of \"j\" failed");
        assert!(body.contains("3 more times over 15 minutes") && body.contains("next scheduled backup"), "{body}");
        // Other failures pass on the engine's message.
        let ready = retry::Reach::Ready { retries_used: 0 };
        let (_, body) = failure_notice(&job, &ready, Some(&summary(RunStatus::Failed, Some("source not available: /x"))), &p).unwrap();
        assert_eq!(body, "source not available: /x");
        // Success, warnings and a stopped job raise nothing.
        assert!(failure_notice(&job, &ready, Some(&summary(RunStatus::Ok, None)), &p).is_none());
        assert!(failure_notice(&job, &ready, Some(&summary(RunStatus::Warnings, None)), &p).is_none());
        assert!(failure_notice(&job, &retry::Reach::Cancelled, Some(&summary(RunStatus::Failed, None)), &p).is_none());
    }

    #[test]
    fn assistant_can_change_schedule_but_not_destination() {
        let t = setup();
        AgentControl(t.agent.clone()).set_schedule(t.id, Schedule::Manual).unwrap();
        let j = t.agent.store().unwrap().get_job(t.id).unwrap().unwrap();
        assert_eq!(j.schedule, Schedule::Manual);
        assert_eq!(j.dest_root, t.dst.to_string_lossy());
    }
    #[test]
    fn editing_exclude_patterns_in_the_app_applies_to_the_next_run() {
        let t = setup();
        fs::write(t.src.join("a.txt"), b"1").unwrap();
        fs::write(t.src.join("b.tmp"), b"2").unwrap();
        fs::create_dir_all(t.src.join("node_modules")).unwrap();
        fs::write(t.src.join("node_modules/x.js"), b"3").unwrap();
        let ui = |m: &str, p: Value| handle_ui(&t.agent, &json!({"method": m, "params": p}));
        let mut job = ui("get_job", json!({"job_id": t.id}))["result"]["job"].clone();
        // A broken pattern is refused with the pattern named, and the saved job is unchanged.
        job["exclude_names"] = json!(["*.tmp", "[oops"]);
        let r = ui("save_job", json!({"job": job}));
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("[oops"), "{r}");
        assert!(ui("get_job", json!({"job_id": t.id}))["result"]["job"]["exclude_names"].as_array().unwrap().is_empty());
        job["exclude_names"] = json!(["*.tmp", "node_modules/"]);
        assert_eq!(ui("save_job", json!({"job": job}))["result"]["job_id"], t.id);
        assert_eq!(ui("get_job", json!({"job_id": t.id}))["result"]["job"]["exclude_names"], json!(["*.tmp", "node_modules/"]));
        t.agent.start_job(t.id).unwrap();
        assert!(t.dst.join("mac/src/a.txt").exists());
        assert!(!t.dst.join("mac/src/b.tmp").exists() && !t.dst.join("mac/src/node_modules").exists());
        let v = ui("verify_job", json!({"job_id": t.id}))["result"].clone();
        assert_eq!((v["checked"].as_u64(), v["excluded"].as_u64()), (Some(1), Some(2)));
    }
}

#[cfg(test)]
mod restore_tests {
    use super::*;
    use std::fs;

    fn setup() -> (tempfile::TempDir, PathBuf, Arc<Agent>, JobId) {
        let t = tempfile::tempdir().unwrap();
        let (src, dst) = (t.path().join("src"), t.path().join("nas"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a"), b"1").unwrap();
        let agent = Agent::new_sync(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap()).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&agent, &json!({"method": m, "params": p}));
        ui("init_destination", json!({"path": dst}));
        let job = Job { id: 0, name: "j".into(), folders: vec![FolderPair { source: src.to_string_lossy().into(), dest: "mac/src".into() }],
            dest_root: dst.to_string_lossy().into(), schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
        let id = ui("save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();
        agent.start_job(id).unwrap();
        (t, src, agent, id)
    }

    #[test]
    fn restore_is_not_an_assistant_tool() {
        let names: Vec<String> = backer_mcp::tool_list().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap_or("").to_string()).collect();
        assert!(names.iter().all(|n| !n.contains("restore") && !n.contains("browse")), "{names:?}");
    }

    #[test]
    fn restore_works_after_the_trial_ends() {
        let (t, src, agent, id) = setup();
        let started = now_ts().as_second() - 30 * 86_400;
        fs::write(t.path().join("license.json"), json!({"first_run": started, "last_seen": started, "key": null}).to_string()).unwrap();
        let agent2 = Agent::new_sync(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap()).unwrap();
        drop(agent);
        fs::remove_file(src.join("a")).unwrap();
        let ui = |m: &str, p: Value| handle_ui(&agent2, &json!({"method": m, "params": p}));
        assert_eq!(ui("license_status", json!({}))["result"]["state"], "expired");
        let plan = ui("plan_restore", json!({"job_id": id, "paths": ["mac/src/a"]}));
        assert_eq!(ui("start_restore", json!({"plan_id": plan["result"]["plan_id"], "replace": false}))["ok"], true);
        assert_eq!(fs::read(src.join("a")).unwrap(), b"1");
    }

    #[test]
    fn stale_or_unknown_plans_are_refused() {
        let (_t, _src, agent, id) = setup();
        let ui = |m: &str, p: Value| handle_ui(&agent, &json!({"method": m, "params": p}));
        assert_eq!(ui("start_restore", json!({"plan_id": 999}))["ok"], false);
        // Only the newest few plans are kept.
        let first = ui("plan_restore", json!({"job_id": id, "paths": ["mac/src"]}))["result"]["plan_id"].clone();
        for _ in 0..5 {
            ui("plan_restore", json!({"job_id": id, "paths": ["mac/src"]}));
        }
        assert!(ui("start_restore", json!({"plan_id": first}))["error"].as_str().unwrap().contains("out of date"));
        assert_eq!(ui("plan_restore", json!({"job_id": id, "paths": []}))["ok"], false);
    }

    #[test]
    fn backups_wait_while_restoring_into_the_job() {
        let (_t, _src, agent, id) = setup();
        // Pretend a restore is in progress for this job.
        let plan = agent.plan_restore(id, &json!({"paths": ["mac/src"]})).unwrap();
        assert!(plan["plan_id"].as_u64().is_some());
        agent.fake_running_restore(id);
        assert!(agent.restoring(id));
        assert!(agent.start_job(id).unwrap_err().to_string().contains("restoring"));
        assert_eq!(agent.start_job_as(id, Trigger::Schedule).unwrap(), Start::AlreadyRunning);
        assert!(agent.start_restore(plan["plan_id"].as_u64().unwrap(), false).unwrap_err().contains("already in progress"));
    }
}
