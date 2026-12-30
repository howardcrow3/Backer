//! Anonymous usage statistics: counts which features are used, and once a day sends one summary to the High Turtle
//! usage service. What is counted and sent, and why nothing in it identifies anyone, is in
//! `backer_license::usage`. Always on, part of the terms the user accepts at first run; Settings describes it.

use std::sync::Mutex;

use backer_license::usage::{self, Signal, State};

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::data_folder().join("usage.json")
}

/// Runs `f` on the saved state and writes it back if `f` says it changed.
fn with<R>(f: impl FnOnce(&mut State) -> (R, bool)) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| {
        let mut s: State = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if s.first_day.is_none() {
            s.first_day = Some(usage::today_utc());
        }
        s
    });
    let (r, changed) = f(st);
    if changed {
        let _ = std::fs::create_dir_all(crate::data_folder());
        if let Ok(b) = serde_json::to_vec(st) {
            let _ = std::fs::write(path(), b);
        }
    }
    r
}

/// Counts one event for a catalog feature.
pub fn mark(id: &str, signal: Signal) {
    with(|s| {
        let before = s.counts.get(id).cloned();
        s.mark(id, signal, &usage::today_utc());
        ((), s.counts.get(id) != before.as_ref())
    })
}

/// Counts an agent call by what it stands for (most of Backer's features are agent calls).
pub fn agent_call(method: &str, ok: bool) {
    if let Some((id, signal)) = usage::agent_method(method) {
        mark(id, if ok { signal } else { Signal::Abandoned });
    }
}

#[tauri::command]
pub fn usage_mark(feature: String, signal: String) {
    if let Some(s) = Signal::parse(&signal) {
        mark(&feature, s);
    }
}

#[tauri::command]
pub fn usage_status() -> serde_json::Value {
    with(|s| (serde_json::json!({ "notice_seen": s.notice_seen, "fields": crate::about::link_url("usage") }), false))
}

#[tauri::command]
/// The user accepted the terms in the first-run step.
pub fn usage_notice_seen() {
    with(|s| {
        s.notice_seen = true;
        ((), true)
    })
}

/// The daily sender. Development builds never send.
pub fn start() {
    if cfg!(debug_assertions) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(90));
        loop {
            send_if_due();
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
}

fn send_if_due() {
    let today = usage::today_utc();
    // Our own computers send nothing (usage::our_machine, ~/.turtlebox-internal).
    if usage::our_machine() {
        return;
    }
    // Nothing is sent until the user has accepted the terms (first-run step), which include these statistics.
    if !with(|s| (s.due(&today) && s.notice_seen, false)) {
        return;
    }
    // Facts from the agent; if it is not answering, try again in an hour.
    let Ok(jobs) = crate::call("list_jobs", serde_json::json!({})) else { return };
    let (license, trial_day) = match crate::call("license_status", serde_json::json!({})) {
        Ok(l) => usage::license_of(&l, 14),
        Err(_) => ("none", None),
    };
    let runs: Vec<serde_json::Value> = jobs
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|j| j["job"]["id"].as_i64())
        .filter_map(|id| crate::call("list_runs", serde_json::json!({ "job_id": id, "limit": 100 })).ok())
        .flat_map(|r| r.as_array().cloned().unwrap_or_default())
        .collect();
    let facts = usage::Facts {
        version: env!("BACKER_VERSION"),
        os: if cfg!(target_os = "windows") { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" },
        os_version: None,
        arch: if cfg!(target_arch = "x86_64") { Some("x64") } else if cfg!(target_arch = "aarch64") { Some("arm64") } else { None },
        license,
        trial_day,
        settings: usage::job_settings(&jobs),
    };
    let body = with(|s| {
        usage::count_runs(s, &runs, &today);
        (usage::summary(s, &facts, &today).to_string(), true)
    });
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(8)).timeout(std::time::Duration::from_secs(20)).build();
    match agent.post(usage::USAGE_URL).set("content-type", "application/json").send_string(&body) {
        // 400: the service refused this summary's shape; drop it rather than send it again every day.
        Ok(_) | Err(ureq::Error::Status(400, _)) => with(|s| {
            s.sent(&today);
            ((), true)
        }),
        // Offline, rate limited or a server problem: keep the counts and try again later.
        Err(_) => {}
    }
}
