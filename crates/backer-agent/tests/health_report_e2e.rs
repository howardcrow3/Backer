//! Issue 64: the weekly backup health report, through the real agent, store, engine, app API and MCP tool.
use backer_agent::notify::RecordingNotifier;
use backer_agent::retry::RetryPolicy;
use backer_agent::{handle_ui, Agent, AgentControl};
use backer_mcp::Control;
use jiff::{tz::TimeZone, Span, Timestamp};
use serde_json::{json, Value};
use std::fs;
use std::sync::Arc;
use std::time::Duration;

fn ui(agent: &Arc<Agent>, m: &str, p: Value) -> Value {
    let r = handle_ui(agent, &json!({"method": m, "params": p}));
    assert_eq!(r["ok"], true, "{m}: {r}");
    r["result"].clone()
}

fn days(n: i64) -> Timestamp {
    Timestamp::now().checked_add(Span::new().hours(24 * n)).unwrap()
}

#[test]
fn the_weekly_report_says_you_are_backed_up_and_names_what_fell_behind() {
    let t = tempfile::tempdir().unwrap();
    let (src, nas) = (t.path().join("src"), t.path().join("nas"));
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&nas).unwrap();
    for i in 0..3 {
        fs::write(src.join(format!("f{i}.txt")), format!("file {i}")).unwrap();
    }
    let notes = Arc::new(RecordingNotifier::default());
    let agent = Agent::new_sync_with(t.path().join("db.sqlite"), TimeZone::get("America/Los_Angeles").unwrap(), RetryPolicy { retries: 0, delay: Duration::ZERO }, notes.clone()).unwrap();
    ui(&agent, "init_destination", json!({"path": nas}));
    let job = json!({"id": 0, "name": "Docs", "dest_root": nas, "schedule": {"kind": "daily", "hour": 2, "minute": 0}, "paused": false, "catch_up": true,
        "exclude_names": [], "max_file_bytes": null, "alert_after_days": 30, "folders": [{"source": src, "dest": "mac/src"}]});
    let id = ui(&agent, "save_job", json!({"job": job}))["job_id"].as_i64().unwrap();
    ui(&agent, "run_job", json!({"job_id": id}));
    ui(&agent, "start_verification", json!({"job_id": id}));

    // In the app, right now.
    let h = ui(&agent, "health_report", json!({}));
    assert_eq!(h["now"]["headline"], "Your backup job is protected. 3 files. Last checked today. Nothing skipped.", "{h}");
    assert_eq!(h["now"]["menu_line"], "Protected, checked today");
    assert_eq!(h["enabled"], true, "on by default");
    assert!(h["last"].is_null());

    // For an assistant: "am I backed up?"
    let mcp = AgentControl(agent.clone()).backup_health().unwrap();
    assert_eq!(mcp["jobs_protected"], 1);
    assert_eq!(mcp["files"], 3);
    let rpc = backer_mcp::handle(&AgentControl(agent.clone()), &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"backup_health","arguments":{}}})).unwrap();
    assert!(rpc["result"]["content"][0]["text"].as_str().unwrap().contains("Your backup job is protected"), "{rpc}");

    // A new install does not report at once; the first Sunday slot does, once. (The job alerts after 30 days without
    // a backup, so the weeks skipped here do not make it stale.)
    assert!(agent.health_tick(Timestamp::now()).is_none());
    assert!(notes.0.lock().unwrap().is_empty());
    let week1 = days(8);
    let r = agent.health_tick(week1).expect("a Sunday slot passed");
    assert_eq!(r.jobs_protected, 1);
    assert!(agent.health_tick(week1).is_none(), "once per slot");
    {
        let n = notes.0.lock().unwrap();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!(n[0].0, "Weekly backup report");
        assert!(n[0].1.starts_with("Your backup job is protected. 3 files."), "{}", n[0].1);
    }
    assert_eq!(ui(&agent, "health_report", json!({}))["last"]["at"], week1.as_second(), "the card shows the last weekly report");

    // A job that fell behind is named, and the title says something needs attention.
    let mut j: Value = ui(&agent, "get_job", json!({"job_id": id}))["job"].clone();
    j["paused"] = json!(true);
    ui(&agent, "save_job", json!({"job": j}));
    let r = agent.health_tick(days(16)).expect("next week");
    assert_eq!(r.attention, ["Docs is paused."]);
    {
        let n = notes.0.lock().unwrap();
        assert_eq!(n.len(), 2);
        assert_eq!(n[1].0, "Weekly backup report: 1 job needs attention");
        assert!(n[1].1.starts_with("0 of 1 jobs protected.") && n[1].1.ends_with("Docs is paused."), "{}", n[1].1);
    }

    // Turned off: the report is still made for the app, but no notification.
    assert_eq!(ui(&agent, "set_health_report", json!({"enabled": false}))["enabled"], false);
    assert!(agent.health_tick(days(24)).is_some());
    assert_eq!(notes.0.lock().unwrap().len(), 2);
    assert_eq!(ui(&agent, "health_report", json!({}))["enabled"], false, "the choice is kept");
}
