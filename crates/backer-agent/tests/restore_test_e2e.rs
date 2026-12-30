//! Issue 63: the monthly restore test, through the real agent, store, restore code and app API. It must restore a
//! sample to a temporary folder, compare checksums, clean up, report in the job, and never change the NAS or the
//! source folders.
use backer_agent::notify::RecordingNotifier;
use backer_agent::retry::RetryPolicy;
use backer_agent::{handle_ui, Agent};
use jiff::{tz::TimeZone, Span, Timestamp};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct T {
    _t: tempfile::TempDir,
    src: PathBuf,
    dst: PathBuf,
    agent: Arc<Agent>,
    notes: Arc<RecordingNotifier>,
    id: i64,
}

fn ui(agent: &Arc<Agent>, m: &str, p: Value) -> Value {
    handle_ui(agent, &json!({"method": m, "params": p}))
}

fn setup() -> T {
    let t = tempfile::tempdir().unwrap();
    let (src, dst) = (t.path().join("src"), t.path().join("nas"));
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::create_dir_all(&dst).unwrap();
    fs::write(src.join("a.txt"), b"alpha").unwrap();
    fs::write(src.join("b.txt"), b"bravo").unwrap();
    fs::write(src.join("sub/a.txt"), b"another alpha").unwrap();
    let notes = Arc::new(RecordingNotifier::default());
    let agent = Agent::new_sync_with(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap(), RetryPolicy { retries: 0, delay: Duration::ZERO }, notes.clone()).unwrap();
    assert_eq!(ui(&agent, "init_destination", json!({"path": dst}))["ok"], true);
    let job = json!({"id": 0, "name": "docs", "dest_root": dst, "schedule": {"kind": "manual"}, "paused": false, "catch_up": true,
        "exclude_names": [], "max_file_bytes": null, "folders": [{"source": src, "dest": "mac/src"}]});
    let id = ui(&agent, "save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();
    assert_eq!(ui(&agent, "run_job", json!({"job_id": id}))["ok"], true);
    T { _t: t, src, dst, agent, notes, id }
}

fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v = vec![];
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            v.extend(tree(&p));
        } else {
            v.push((p.display().to_string(), fs::read(&p).unwrap()));
        }
    }
    v.sort();
    v
}

fn last(t: &T) -> Value {
    ui(&t.agent, "list_restore_tests", json!({"job_id": t.id}))["result"][0].clone()
}

fn leftovers(t: &T) -> bool {
    t.agent.restore_test_scratch().exists()
}

#[test]
fn a_restore_test_passes_cleans_up_and_shows_on_the_job() {
    let t = setup();
    let job = ui(&t.agent, "get_job", json!({"job_id": t.id}))["result"].clone();
    assert_eq!(job["restore_test"]["schedule"], json!({"kind": "monthly", "day": 1, "hour": 4, "minute": 0}), "on by default, monthly");
    assert!(job["restore_test"]["last"].is_null());
    assert!(job["restore_test"]["next"].as_i64().is_some());

    let (nas_before, src_before) = (tree(&t.dst), tree(&t.src));
    assert_eq!(ui(&t.agent, "start_restore_test", json!({"job_id": t.id}))["result"]["started"], true);
    let v = last(&t);
    assert_eq!(v["status"], "ok", "{v}");
    assert_eq!(v["trigger"], "manual");
    let r = &v["report"];
    assert_eq!((r["sampled"].as_u64(), r["restored"].as_u64(), r["passed"].as_u64(), r["failed_total"].as_u64()), (Some(3), Some(3), Some(3), Some(0)));
    assert_eq!(r["bytes"].as_u64(), Some(23));
    assert_eq!(tree(&t.dst), nas_before, "the NAS is only read");
    assert_eq!(tree(&t.src), src_before, "the source folders are not touched");
    assert!(!leftovers(&t), "the restored sample is deleted");
    assert!(t.notes.0.lock().unwrap().is_empty(), "a pass is not announced");
    let shown = ui(&t.agent, "get_job", json!({"job_id": t.id}))["result"]["restore_test"].clone();
    assert_eq!(shown["last"]["report"]["passed"], 3);
    assert_eq!(ui(&t.agent, "restore_test_status", json!({}))["result"]["running"], false);
}

#[test]
fn a_damaged_nas_copy_fails_the_test_and_the_person_is_told() {
    let t = setup();
    // Same size, different bytes: the NAS did not notice.
    fs::write(t.dst.join("mac/src/b.txt"), b"BRAVO").unwrap();
    assert_eq!(ui(&t.agent, "start_restore_test", json!({"job_id": t.id}))["result"]["started"], true);
    let v = last(&t);
    assert_eq!(v["status"], "problems", "{v}");
    assert_eq!(v["report"]["passed"], 2);
    assert_eq!(v["report"]["failed"][0][0], "mac/src/b.txt");
    assert_eq!(fs::read(t.dst.join("mac/src/b.txt")).unwrap(), b"BRAVO", "the test does not repair or remove anything");
    let notes = t.notes.0.lock().unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].0, "Restore test found problems with docs");
    assert!(notes[0].1.contains("1 of 3 files"), "{}", notes[0].1);
}

#[test]
fn an_unreachable_nas_is_reported_as_could_not_finish() {
    let t = setup();
    fs::rename(&t.dst, t.dst.with_extension("away")).unwrap();
    assert_eq!(ui(&t.agent, "start_restore_test", json!({"job_id": t.id}))["result"]["started"], true);
    let v = last(&t);
    assert_eq!(v["status"], "failed", "{v}");
    assert!(v["message"].as_str().unwrap().len() > 3);
    assert_eq!(t.notes.0.lock().unwrap()[0].0, "Backer could not test restoring docs");
}

#[test]
fn the_schedule_runs_it_monthly_and_off_means_off() {
    let t = setup();
    let ok = ui(&t.agent, "start_restore_test", json!({"job_id": t.id}));
    assert_eq!(ok["result"]["started"], true);
    // Intervals are refused: this is a monthly kind of job.
    let bad = ui(&t.agent, "set_restore_test_schedule", json!({"job_id": t.id, "schedule": {"kind": "every_hours", "hours": 2}}));
    assert_eq!(bad["ok"], false);
    // Off: two months later nothing new has run.
    ui(&t.agent, "set_restore_test_schedule", json!({"job_id": t.id, "schedule": {"kind": "manual"}}));
    let later = Timestamp::now().checked_add(Span::new().hours(24 * 62)).unwrap();
    t.agent.tick(later).unwrap();
    assert_eq!(ui(&t.agent, "list_restore_tests", json!({"job_id": t.id}))["result"].as_array().unwrap().len(), 1);
    // Back on: the missed monthly slot runs once.
    let on = ui(&t.agent, "set_restore_test_schedule", json!({"job_id": t.id, "schedule": {"kind": "monthly", "day": 1, "hour": 4, "minute": 0}}));
    assert_eq!(on["ok"], true, "{on}");
    t.agent.tick(later).unwrap();
    let all = ui(&t.agent, "list_restore_tests", json!({"job_id": t.id}))["result"].clone();
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    assert_eq!(all[0]["trigger"], "schedule");
    assert_eq!(all[0]["status"], "ok");
}

#[test]
fn a_job_with_nothing_backed_up_has_nothing_to_test() {
    let t = setup();
    let empty = t._t.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let job = json!({"id": 0, "name": "new", "dest_root": t.dst, "schedule": {"kind": "manual"}, "paused": false, "catch_up": true,
        "exclude_names": [], "max_file_bytes": null, "folders": [{"source": empty, "dest": "mac/empty"}]});
    let id = ui(&t.agent, "save_job", json!({"job": job}))["result"]["job_id"].as_i64().unwrap();
    let r = ui(&t.agent, "start_restore_test", json!({"job_id": id}));
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("Nothing has been backed up"), "{r}");
}
