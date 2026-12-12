//! Integration test: a Photos library whose originals are only in iCloud (Optimize Mac Storage)
//! turns a run into a run with warnings, says how many originals are missing, and fails nothing.
use backer_connector::MountedConnector;
use backer_core::*;
use backer_engine::{photos, run_job, NoProgress};
use backer_store::Store;
use rusqlite::Connection;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// `missing` photos are in iCloud only; `local` are in iCloud and downloaded.
fn library(at: &Path, missing: usize, local: usize) {
    fs::create_dir_all(at.join("database")).unwrap();
    let c = Connection::open(at.join("database/Photos.sqlite")).unwrap();
    c.execute_batch("CREATE TABLE ZASSET (Z_PK INTEGER PRIMARY KEY, ZDIRECTORY VARCHAR, ZFILENAME VARCHAR, ZTRASHEDSTATE INTEGER, ZCLOUDLOCALSTATE INTEGER, ZCLOUDBATCHPUBLISHDATE TIMESTAMP)").unwrap();
    for i in 0..missing + local {
        let (dir, name) = (format!("{:X}", i % 16), format!("IMG_{i:04}.heic"));
        c.execute("INSERT INTO ZASSET (ZDIRECTORY, ZFILENAME, ZTRASHEDSTATE, ZCLOUDLOCALSTATE) VALUES (?1, ?2, 0, 1)", [&dir, &name]).unwrap();
        if i >= missing {
            fs::create_dir_all(at.join("originals").join(&dir)).unwrap();
            fs::write(at.join("originals").join(&dir).join(&name), b"full-size").unwrap();
        }
    }
}

fn setup(missing: usize, local: usize) -> (tempfile::TempDir, tempfile::TempDir, Store, MountedConnector, Job) {
    let s = tempfile::tempdir().unwrap();
    let d = tempfile::tempdir().unwrap();
    let pics = s.path().join("Pictures");
    library(&pics.join("Photos Library.photoslibrary"), missing, local);
    fs::write(pics.join("note.txt"), b"hi").unwrap();
    let conn = MountedConnector::new(d.path());
    conn.init_marker().unwrap();
    let store = Store::open_memory().unwrap();
    let mut job = Job { id: 0, name: "Pictures".into(), folders: vec![FolderPair { source: pics.to_string_lossy().into(), dest: "mac/Pictures".into() }],
        dest_root: d.path().to_string_lossy().into(), schedule: Schedule::Manual, paused: false, catch_up: true, exclude_names: vec![], max_file_bytes: None, alert_after_days: None };
    store.save_job(&mut job).unwrap();
    (s, d, store, conn, job)
}

#[test]
fn icloud_only_originals_are_a_warning_with_a_count() {
    let (s, _d, store, conn, job) = setup(2140, 3);
    let r = run_job(&store, &conn, &job, 1, &AtomicBool::new(false), &NoProgress).unwrap();
    assert_eq!(r.status, RunStatus::Warnings, "a warning, not a failed run");
    assert_eq!(r.stats.warnings, 1);
    assert_eq!(r.stats.copied, 3 + 1 + 1, "everything that is here is still copied (3 originals, the database, note.txt)");
    let rep = store.run_report(r.id).unwrap();
    let g = rep.issues.iter().find(|g| g.cause.contains(photos::WARNING_MARK)).expect("the Photos warning is in Needs attention");
    assert_eq!(g.kind, "warning");
    assert_eq!(g.cause, "Photos is set to Optimize Mac Storage: 2,140 originals are only in iCloud and weren’t backed up");
    assert!(g.sample[0].ends_with("Photos Library.photoslibrary"), "{:?}", g.sample);

    // The same finding is available before the first run, from the folder the person picked.
    let found = photos::check_folders(&[s.path().join("Pictures")]);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].icloud_only, found[0].in_icloud), (2140, 2143));
}

#[test]
fn downloaded_originals_raise_nothing() {
    let (_s, _d, store, conn, job) = setup(0, 4);
    let r = run_job(&store, &conn, &job, 1, &AtomicBool::new(false), &NoProgress).unwrap();
    assert_eq!(r.status, RunStatus::Ok);
    assert_eq!(r.stats.warnings, 0);
}

#[test]
fn an_excluded_library_is_not_checked() {
    let (_s, _d, store, conn, mut job) = setup(5, 0);
    job.exclude_names = vec!["*.photoslibrary/".into()];
    store.save_job(&mut job).unwrap();
    let r = run_job(&store, &conn, &job, 1, &AtomicBool::new(false), &NoProgress).unwrap();
    assert_eq!(r.status, RunStatus::Ok, "the person chose to leave the library out");
}
