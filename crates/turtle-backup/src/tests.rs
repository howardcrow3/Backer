use super::*;
use std::path::Path;

fn at(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
}

fn weekly() -> BackupSettings {
    BackupSettings::default()
}

// 2026-12-06 is a Sunday.

#[test]
fn default_is_weekly_sunday_2am_keep_10() {
    let s = BackupSettings::default();
    assert_eq!(s.frequency, Frequency::Weekly);
    assert_eq!((s.weekday, s.hour, s.minute), (0, 2, 0));
    assert_eq!(s.keep, 10);
    assert_eq!(s.folder, None);
}

#[test]
fn weekly_previous_and_next_slots() {
    let s = weekly();
    // Wednesday: the last slot was Sunday 2 AM, the next is the coming Sunday.
    assert_eq!(
        s.previous_slot(at("2026-12-09 15:00")),
        Some(at("2026-12-06 02:00"))
    );
    assert_eq!(
        s.next_slot(at("2026-12-09 15:00")),
        Some(at("2026-12-13 02:00"))
    );
    // Sunday 1:59 AM: still last week's.
    assert_eq!(
        s.previous_slot(at("2026-12-06 01:59")),
        Some(at("2026-11-29 02:00"))
    );
    assert_eq!(
        s.next_slot(at("2026-12-06 01:59")),
        Some(at("2026-12-06 02:00"))
    );
    // Exactly 2 AM counts.
    assert_eq!(
        s.previous_slot(at("2026-12-06 02:00")),
        Some(at("2026-12-06 02:00"))
    );
}

#[test]
fn weekly_on_another_day() {
    let s = BackupSettings {
        weekday: 3,
        hour: 22,
        ..weekly()
    }; // Wednesday 10 PM
    assert_eq!(
        s.previous_slot(at("2026-12-06 12:00")),
        Some(at("2026-12-02 22:00"))
    );
    assert_eq!(
        s.next_slot(at("2026-12-06 12:00")),
        Some(at("2026-12-09 22:00"))
    );
}

#[test]
fn daily_slots() {
    let s = BackupSettings {
        frequency: Frequency::Daily,
        hour: 2,
        ..weekly()
    };
    assert_eq!(
        s.previous_slot(at("2026-12-09 01:00")),
        Some(at("2026-12-08 02:00"))
    );
    assert_eq!(
        s.previous_slot(at("2026-12-09 03:00")),
        Some(at("2026-12-09 02:00"))
    );
    assert_eq!(
        s.next_slot(at("2026-12-09 03:00")),
        Some(at("2026-12-10 02:00"))
    );
}

#[test]
fn monthly_slots_cross_years() {
    let s = BackupSettings {
        frequency: Frequency::Monthly,
        day_of_month: 15,
        ..weekly()
    };
    assert_eq!(
        s.previous_slot(at("2026-12-20 00:00")),
        Some(at("2026-12-15 02:00"))
    );
    assert_eq!(
        s.previous_slot(at("2026-12-10 00:00")),
        Some(at("2026-11-15 02:00"))
    );
    assert_eq!(
        s.next_slot(at("2026-12-20 00:00")),
        Some(at("2027-01-15 02:00"))
    );
    assert_eq!(
        s.previous_slot(at("2027-01-03 00:00")),
        Some(at("2026-12-15 02:00"))
    );
}

#[test]
fn off_never_has_slots_and_is_never_due() {
    let s = BackupSettings {
        frequency: Frequency::Off,
        ..weekly()
    };
    assert_eq!(s.previous_slot(at("2026-12-09 15:00")), None);
    assert_eq!(s.next_slot(at("2026-12-09 15:00")), None);
    assert!(!is_due(
        &s,
        &BackupStatus::default(),
        at("2026-12-09 15:00")
    ));
}

#[test]
fn first_run_waits_for_the_first_slot() {
    let s = weekly();
    let status = BackupStatus::default().start(at("2026-12-09 15:00"));
    assert!(!is_due(&s, &status, at("2026-12-09 15:00")));
    assert!(!is_due(&s, &status, at("2026-12-13 01:59")));
    assert!(is_due(&s, &status, at("2026-12-13 02:00")));
}

#[test]
fn a_missed_backup_runs_at_the_next_launch() {
    let s = weekly();
    let status = BackupStatus {
        since: Some(at("2026-11-01 00:00")),
        last_success: Some(at("2026-11-29 02:00")),
        ..Default::default()
    };
    // The computer was off all Sunday; it is opened Tuesday.
    assert!(is_due(&s, &status, at("2026-12-08 09:00")));
    // Even weeks later, one backup catches up (it isn't due again until the next Sunday).
    let done = status.succeeded(
        at("2026-12-08 09:00"),
        &BackupOutcome {
            path: "x".into(),
            bytes: 1,
            removed: vec![],
        },
    );
    assert!(!is_due(&s, &done, at("2026-12-08 09:01")));
    assert!(!is_due(&s, &done, at("2026-12-13 01:00")));
    assert!(is_due(&s, &done, at("2026-12-13 02:00")));
}

#[test]
fn a_failure_is_retried_after_an_hour_not_every_minute() {
    let s = weekly();
    let status = BackupStatus {
        since: Some(at("2026-11-01 00:00")),
        last_success: Some(at("2026-11-29 02:00")),
        ..Default::default()
    }
    .failed(at("2026-12-06 02:00"), "drive missing");
    assert!(status.failing());
    assert!(!is_due(&s, &status, at("2026-12-06 02:30")));
    assert!(is_due(&s, &status, at("2026-12-06 03:00")));
}

#[test]
fn changing_settings_does_not_fire_for_a_time_already_past() {
    let s = BackupSettings {
        frequency: Frequency::Daily,
        ..weekly()
    };
    let status = BackupStatus {
        since: Some(at("2026-11-01 00:00")),
        last_success: Some(at("2026-12-06 02:00")),
        ..Default::default()
    };
    // Switching to daily on Wednesday afternoon would otherwise run at once.
    assert!(is_due(&s, &status, at("2026-12-09 15:00")));
    let status = status.restart(at("2026-12-09 15:00"));
    assert!(!is_due(&s, &status, at("2026-12-09 15:00")));
    assert!(is_due(&s, &status, at("2026-12-10 02:00")));
}

#[test]
fn settings_validate_with_plain_errors() {
    assert!(BackupSettings {
        keep: 0,
        ..weekly()
    }
    .validated()
    .is_err());
    assert!(BackupSettings {
        keep: 101,
        ..weekly()
    }
    .validated()
    .is_err());
    assert!(BackupSettings {
        weekday: 7,
        ..weekly()
    }
    .validated()
    .is_err());
    assert!(BackupSettings {
        day_of_month: 29,
        ..weekly()
    }
    .validated()
    .is_err());
    assert!(BackupSettings {
        hour: 24,
        ..weekly()
    }
    .validated()
    .is_err());
    assert!(BackupSettings {
        folder: Some("relative/dir".into()),
        ..weekly()
    }
    .validated()
    .is_err());
    let blank = BackupSettings {
        folder: Some("  ".into()),
        ..weekly()
    }
    .validated()
    .unwrap();
    assert_eq!(blank.folder, None);
    let abs = std::env::temp_dir().join("x").to_string_lossy().to_string();
    let ok = BackupSettings {
        folder: Some(format!(" {abs} ")),
        keep: 3,
        ..weekly()
    }
    .validated()
    .unwrap();
    assert_eq!(ok.folder.as_deref(), Some(abs.as_str()));
}

#[test]
fn settings_and_status_round_trip_as_json() {
    let s = BackupSettings {
        frequency: Frequency::Monthly,
        day_of_month: 9,
        keep: 4,
        ..weekly()
    };
    assert_eq!(BackupSettings::from_json(Some(&s.to_json())), s);
    assert_eq!(BackupSettings::from_json(None), BackupSettings::default());
    assert_eq!(
        BackupSettings::from_json(Some("not json")),
        BackupSettings::default()
    );
    // A partial or out-of-range value is filled in and pulled into range.
    let partial = BackupSettings::from_json(Some(r#"{"frequency":"daily","keep":0}"#));
    assert_eq!(partial.frequency, Frequency::Daily);
    assert_eq!(partial.keep, 1);
    assert_eq!(partial.hour, 2);
    let st = BackupStatus::default()
        .start(at("2026-12-01 10:00"))
        .failed(at("2026-12-02 02:00"), "no");
    assert_eq!(BackupStatus::from_json(Some(&st.to_json())), st);
    assert!(st.to_json().contains("lastError"));
}

#[test]
fn names_sort_by_time_and_parse_back() {
    let n = Naming::new("golden", ".db");
    let name = n.file_name(at("2026-12-06 02:00"), 1);
    assert_eq!(name, "golden-backup-2026-12-06-020000.db");
    assert_eq!(n.parse(&name), Some(at("2026-12-06 02:00")));
    assert_eq!(
        n.parse("golden-backup-2026-12-06-020000-3.db"),
        Some(at("2026-12-06 02:00"))
    );
    for other in [
        "golden.db",
        "golden-backup-2026-12-06.json",
        "golden-backup-2026-12-06-020000.db.partial",
        "golden-backup-2026-12-06-020000-.db",
        "golden-backup-2026-12-06-020000-x.db",
        "ceevee-backup-2026-12-06-020000.db",
        "golden-backup-2026-13-06-020000.db",
        "golden-backup-2026-12-06-020000.dbx",
    ] {
        assert_eq!(n.parse(other), None, "{other}");
    }
}

fn write_ok(content: &'static [u8]) -> impl FnOnce(&Path) -> Result<(), String> {
    move |p: &Path| std::fs::write(p, content).map_err(|e| e.to_string())
}

#[test]
fn run_writes_a_named_file_and_keeps_only_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Backups");
    let n = Naming::new("golden", "db");
    // Someone else's file in the same folder is never touched.
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.txt"), b"mine").unwrap();
    std::fs::write(
        folder.join("golden-backup-2026-12-06.json"),
        b"older JSON export",
    )
    .unwrap();
    let mut last = None;
    for day in 1..=5 {
        let out = run_backup(
            &folder,
            &n,
            at(&format!("2026-12-0{day} 02:00")),
            3,
            write_ok(b"snapshot"),
        )
        .unwrap();
        assert!(out.path.exists());
        assert_eq!(out.bytes, 8);
        if day == 4 {
            assert_eq!(
                out.removed,
                vec![folder.join("golden-backup-2026-12-01-020000.db")]
            );
        }
        last = Some(out);
    }
    let left: Vec<String> = list_backups(&folder, &n)
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(
        left,
        vec![
            "golden-backup-2026-12-05-020000.db",
            "golden-backup-2026-12-04-020000.db",
            "golden-backup-2026-12-03-020000.db"
        ]
    );
    assert_eq!(
        last.unwrap().path,
        folder.join("golden-backup-2026-12-05-020000.db")
    );
    assert!(folder.join("notes.txt").exists());
    assert!(folder.join("golden-backup-2026-12-06.json").exists());
}

#[test]
fn two_backups_in_the_same_second_both_survive() {
    let dir = tempfile::tempdir().unwrap();
    let n = Naming::new("golden", "db");
    let a = run_backup(dir.path(), &n, at("2026-12-06 02:00"), 10, write_ok(b"a")).unwrap();
    let b = run_backup(dir.path(), &n, at("2026-12-06 02:00"), 10, write_ok(b"b")).unwrap();
    assert_ne!(a.path, b.path);
    assert!(b.path.to_string_lossy().ends_with("-2.db"));
    let list = list_backups(dir.path(), &n);
    assert_eq!(list[0].path, b.path, "the later copy is newest");
    // With keep 1, the earlier copy goes.
    assert_eq!(prune(dir.path(), &n, 1), vec![a.path]);
}

#[test]
fn a_failed_snapshot_leaves_nothing_behind_and_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let n = Naming::new("golden", "db");
    for day in 1..=3 {
        run_backup(
            dir.path(),
            &n,
            at(&format!("2026-12-0{day} 02:00")),
            3,
            write_ok(b"x"),
        )
        .unwrap();
    }
    let err = run_backup(dir.path(), &n, at("2026-12-04 02:00"), 3, |p: &Path| {
        std::fs::write(p, b"half").unwrap();
        Err("disk full".to_string())
    })
    .unwrap_err();
    assert_eq!(err, "disk full");
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        names.len(),
        3,
        "no partial file and no old backup removed: {names:?}"
    );
    // An empty snapshot is a failure too.
    let err = run_backup(dir.path(), &n, at("2026-12-04 02:00"), 3, write_ok(b"")).unwrap_err();
    assert!(err.contains("empty"));
    // So is a snapshot that writes nothing at all.
    assert!(run_backup(dir.path(), &n, at("2026-12-04 02:00"), 3, |_: &Path| Ok(())).is_err());
    assert_eq!(list_backups(dir.path(), &n).len(), 3);
}

#[test]
fn a_folder_that_cannot_be_made_is_a_clear_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a-file");
    std::fs::write(&file, b"x").unwrap();
    let err = run_backup(
        &file.join("sub"),
        &Naming::new("golden", "db"),
        at("2026-12-06 02:00"),
        3,
        write_ok(b"x"),
    )
    .unwrap_err();
    assert!(err.starts_with("Couldn't open the backup folder"), "{err}");
}

#[test]
fn missing_folder_lists_nothing() {
    assert!(list_backups(
        Path::new("/definitely/not/here"),
        &Naming::new("golden", "db")
    )
    .is_empty());
}

#[test]
fn overview_shows_next_run_and_overdue() {
    let dir = tempfile::tempdir().unwrap();
    let n = Naming::new("golden", "db");
    let status = BackupStatus::default().start(at("2026-12-09 15:00"));
    let o = BackupOverview::build(
        weekly(),
        status.clone(),
        dir.path(),
        &n,
        at("2026-12-09 15:00"),
    );
    assert_eq!(o.next_run, Some(at("2026-12-13 02:00")));
    assert_eq!(o.folder, dir.path().to_string_lossy());
    assert_eq!(o.cloud_service, None);
    let late = BackupOverview::build(weekly(), status, dir.path(), &n, at("2026-12-14 08:00"));
    assert_eq!(late.next_run, Some(at("2026-12-14 08:00")));
    let off = BackupOverview::build(
        BackupSettings {
            frequency: Frequency::Off,
            ..weekly()
        },
        BackupStatus::default(),
        dir.path(),
        &n,
        at("2026-12-14 08:00"),
    );
    assert_eq!(off.next_run, None);
}

#[test]
fn cloud_folders_are_recognised() {
    let cases: [(&str, Option<&str>); 12] = [
        (
            "/Users/h/Library/Mobile Documents/com~apple~CloudDocs/Backups",
            Some("iCloud Drive"),
        ),
        (
            "/Users/h/Library/CloudStorage/Dropbox/Backups",
            Some("Dropbox"),
        ),
        (
            "/Users/h/Library/CloudStorage/OneDrive-Personal/Backups",
            Some("OneDrive"),
        ),
        (
            "/Users/h/Library/CloudStorage/GoogleDrive-h@example.com/My Drive/B",
            Some("Google Drive"),
        ),
        (
            "/Users/h/Library/CloudStorage/SomethingElse/B",
            Some("a cloud storage service"),
        ),
        ("/Users/h/Dropbox/Golden", Some("Dropbox")),
        ("/home/h/OneDrive - Contoso/Golden", Some("OneDrive")),
        (
            "/Users/h/Library/Application Support/com.highturtle.golden/Backups",
            None,
        ),
        ("/Volumes/External/Golden Backups", None),
        ("/Users/h/Dropbox Notes/Golden", None),
        ("/Users/h/Documents/Golden", None),
        ("/home/h/onedrive/Golden", Some("OneDrive")),
    ];
    for (path, want) in cases {
        assert_eq!(cloud_service(Path::new(path)), want, "{path}");
    }
}

#[cfg(windows)]
#[test]
fn windows_cloud_folders_are_recognised() {
    assert_eq!(
        cloud_service(Path::new(r"C:\Users\h\OneDrive\Golden")),
        Some("OneDrive")
    );
    assert_eq!(
        cloud_service(Path::new(r"C:\Users\h\iCloudDrive\Golden")),
        Some("iCloud Drive")
    );
    assert_eq!(cloud_service(Path::new(r"D:\Backups\Golden")), None);
}

#[test]
fn a_pending_backup_can_be_finished_after_an_async_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let n = Naming::new("ceevee", "db");
    let p = PendingBackup::begin(dir.path(), &n, at("2026-12-06 02:00")).unwrap();
    assert!(!p.temp_path().exists());
    std::fs::write(p.temp_path(), b"snapshot").unwrap();
    let out = p.finish(Ok(()), 10).unwrap();
    assert_eq!(
        out.path,
        dir.path().join("ceevee-backup-2026-12-06-020000.db")
    );
    assert_eq!(out.bytes, 8);
    // A failed one leaves nothing behind.
    let p = PendingBackup::begin(dir.path(), &n, at("2026-12-07 02:00")).unwrap();
    std::fs::write(p.temp_path(), b"half").unwrap();
    let tmp = p.temp_path().to_path_buf();
    assert_eq!(p.finish(Err("locked".into()), 10).unwrap_err(), "locked");
    assert!(!tmp.exists());
    assert_eq!(list_backups(dir.path(), &n).len(), 1);
}
