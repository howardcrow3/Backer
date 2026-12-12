//! Issue 62: a backup that stops making progress is ended as stalled, the person is notified once with where it
//! stopped, and the job can run again. Drives the real agent, store and engine on real threads; the NAS is a mounted
//! folder whose copy hangs until the test lets it go.
use backer_agent::notify::RecordingNotifier;
use backer_agent::retry::RetryPolicy;
use backer_agent::stall::STALL_SECS;
use backer_agent::{handle_ui, Agent, Start};
use backer_connector::testing::{Gate, Gated};
use backer_connector::MountedConnector;
use backer_core::{FolderPair, Job, RunStatus, Schedule};
use jiff::tz::TimeZone;
use serde_json::{json, Value};
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

#[test]
fn a_backup_that_stops_moving_is_ended_as_stalled_and_the_job_runs_again() {
    let t = tempfile::tempdir().unwrap();
    let (src, nas) = (t.path().join("Movies"), t.path().join("nas"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&nas).unwrap();
    fs::write(src.join("trip.mov"), b"pretend this is large").unwrap();
    let notes = Arc::new(RecordingNotifier::default());
    let agent = Agent::new_threaded_with(t.path().join("db.sqlite"), TimeZone::UTC, RetryPolicy { retries: 0, delay: Duration::ZERO }, notes.clone()).unwrap();
    let ui = |m: &str, p: Value| handle_ui(&agent, &json!({"method": m, "params": p}));
    assert_eq!(ui("init_destination", json!({"path": nas}))["ok"], true);
    let job = Job {
        id: 0,
        name: "Movies".into(),
        folders: vec![FolderPair { source: src.to_string_lossy().into(), dest: "mac/Movies".into() }],
        dest_root: nas.to_string_lossy().into(),
        schedule: Schedule::Manual,
        paused: false,
        catch_up: true,
        exclude_names: vec![],
        max_file_bytes: None,
        alert_after_days: None,
    };
    let id = ui("save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();

    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    agent.set_test_connector(move |root| Some(Box::new(Gated { inner: MountedConnector::new(root), gate: g.clone() })));

    assert_eq!(agent.start_job(id).unwrap(), Start::Started);
    gate.wait_for_stuck(1);
    let started = now();
    assert!(agent.check_stalls(started + STALL_SECS - 60).is_empty(), "not yet 15 minutes");
    assert!(agent.is_running(id));

    assert_eq!(agent.check_stalls(started + STALL_SECS + 60), vec![id]);
    assert!(!agent.is_running(id), "its slot is freed");
    let store = agent.store().unwrap();
    let stalled = store.list_runs(id, 1).unwrap().remove(0);
    assert_eq!(stalled.status, RunStatus::Failed);
    let msg = stalled.message.clone().unwrap();
    assert!(msg.starts_with("Stalled: no progress for 16 minutes while copying") && msg.ends_with("trip.mov"), "{msg}");
    let rep = ui("get_run_summary", json!({"run_id": stalled.id}));
    assert!(rep.to_string().contains("Backer stopped this backup"), "the run summary says where it stopped: {rep}");
    {
        let n = notes.0.lock().unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0].0, "Backup of \"Movies\" stalled");
        assert!(n[0].1.contains("trip.mov"), "{}", n[0].1);
    }
    assert!(agent.check_stalls(started + STALL_SECS * 3).is_empty(), "reported once");

    // The job can run again straight away, while the stuck copy is still hanging.
    assert_eq!(agent.start_job(id).unwrap(), Start::Started);
    gate.wait_for_stuck(2);
    // The NAS answers again: the second run finishes normally, and the first one's late return changes nothing.
    gate.open();
    wait_until("the second run finishes", || !agent.is_running(id));
    wait_until("both threads are done", || store.list_runs(id, 5).unwrap().iter().all(|r| r.status != RunStatus::Running));
    std::thread::sleep(Duration::from_millis(200));
    let runs = store.list_runs(id, 5).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].status, RunStatus::Ok, "{runs:?}");
    assert_eq!(runs[1].id, stalled.id);
    assert_eq!((runs[1].status, runs[1].message.as_deref()), (RunStatus::Failed, Some(msg.as_str())));
    assert_eq!(fs::read(nas.join("mac/Movies/trip.mov")).unwrap(), b"pretend this is large");
    assert_eq!(notes.0.lock().unwrap().len(), 1, "no second notice when the stuck thread comes back");
}
