//! Photos libraries whose full-size originals are only in iCloud.
//!
//! With iCloud Photos set to "Optimize Mac Storage", the Mac keeps smaller versions and leaves the
//! originals in iCloud. A backup of the library then copies the small versions and nobody notices.
//! This module finds `.photoslibrary` packages and counts the photos whose original file is synced
//! to iCloud but missing from the library on this computer: those originals can't be backed up.
//!
//! The count comes from the library's own database (`database/Photos.sqlite`, Photos 5 and later,
//! macOS 10.15+): each asset names its original as `originals/<ZDIRECTORY>/<ZFILENAME>`, and
//! `ZCLOUDLOCALSTATE = 1` marks an asset that is in iCloud. An asset in iCloud whose original
//! file isn't there is an original that lives only in iCloud. The database is only ever opened
//! read-only, and if that fails, a copy of it is read instead, so Photos' own files are never
//! written.
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Suffix of a Photos library package.
const LIBRARY_EXT: &str = "photoslibrary";

/// How deep [`find_libraries`] looks below a chosen folder. Libraries live in ~/Pictures by
/// default, so a few levels are plenty and the check stays quick on big folders.
pub const FIND_DEPTH: usize = 4;

/// What the check found for one library.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PhotosCheck {
    /// The library package.
    pub library: String,
    /// Photos in iCloud whose original isn't on this computer, so it won't be backed up.
    pub icloud_only: u64,
    /// Photos in iCloud in total (not in the trash).
    pub in_icloud: u64,
}

/// Is this path a Photos library package?
pub fn is_library(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(LIBRARY_EXT))
}

/// Photos libraries at or below `folder`, at most [`FIND_DEPTH`] levels down. Doesn't look inside
/// a library, and skips folders it can't read.
pub fn find_libraries(folder: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut it = WalkDir::new(folder).follow_links(false).max_depth(FIND_DEPTH).into_iter();
    while let Some(next) = it.next() {
        let Ok(e) = next else { continue };
        if e.file_type().is_dir() && is_library(e.path()) {
            out.push(e.path().to_path_buf());
            it.skip_current_dir();
        }
    }
    out
}

/// Counts the originals in `library` that are only in iCloud. `Ok(None)` means the library can't
/// be checked this way (an older Photos library, or no database), which is not a problem to report.
/// `Err` means the database is there but couldn't be read.
pub fn check_library(library: &Path) -> Result<Option<PhotosCheck>, String> {
    let db = library.join("database").join("Photos.sqlite");
    if !db.is_file() {
        return Ok(None);
    }
    let counted = match open_read_only(&db).and_then(|c| count(&c, library)) {
        Ok(r) => r,
        // Photos may hold the write-ahead log in a way a read-only reader can't join (for
        // example after it quit without checkpointing). Read a private copy instead.
        Err(_) => with_copy(&db, |c| count(c, library))?,
    };
    Ok(counted.map(|(icloud_only, in_icloud)| PhotosCheck { library: library.display().to_string(), icloud_only, in_icloud }))
}

/// Libraries at or below each folder, with what [`check_library`] found. Libraries that can't be
/// checked are left out.
pub fn check_folders<P: AsRef<Path>>(folders: &[P]) -> Vec<PhotosCheck> {
    let mut out: Vec<PhotosCheck> = Vec::new();
    for f in folders {
        for lib in find_libraries(f.as_ref()) {
            if let Ok(Some(c)) = check_library(&lib) {
                if !out.iter().any(|o| o.library == c.library) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// The warning shown in a run's report for a library with originals only in iCloud. The UI keys
/// its advice on [`WARNING_MARK`], so keep that phrase in the text.
pub fn warning_text(icloud_only: u64) -> String {
    let n = group(icloud_only);
    let (noun, verb) = if icloud_only == 1 { ("original is", "wasn’t") } else { ("originals are", "weren’t") };
    format!("Photos is set to Optimize Mac Storage: {n} {noun} {WARNING_MARK} and {verb} backed up")
}

/// Phrase every Photos warning contains, for grouping and for the UI's advice.
pub const WARNING_MARK: &str = "only in iCloud";

/// 2140 → "2,140".
fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn open_read_only(db: &Path) -> Result<Connection, String> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
    c.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
    Ok(c)
}

/// Copies the database and its write-ahead log into a private temporary folder, reads the copy,
/// and removes the folder.
fn with_copy<T>(db: &Path, f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!("backer-photos-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = (|| {
        let copy = dir.join("Photos.sqlite");
        std::fs::copy(db, &copy).map_err(|e| e.to_string())?;
        for ext in ["sqlite-wal", "sqlite-shm"] {
            let side = db.with_extension(ext);
            if side.is_file() {
                std::fs::copy(&side, copy.with_extension(ext)).map_err(|e| e.to_string())?;
            }
        }
        let c = Connection::open(&copy).map_err(|e| e.to_string())?;
        f(&c)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn has_column(c: &Connection, table: &str, col: &str) -> Result<bool, String> {
    let mut st = c.prepare(&format!("PRAGMA table_info({table})")).map_err(|e| e.to_string())?;
    let names = st.query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?;
    for n in names {
        if n.map_err(|e| e.to_string())?.eq_ignore_ascii_case(col) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// (originals only in iCloud, photos in iCloud), or None when the schema isn't one we know.
fn count(c: &Connection, library: &Path) -> Result<Option<(u64, u64)>, String> {
    // ZASSET since macOS 13; ZGENERICASSET on macOS 10.15 to 12.
    let mut table = None;
    for t in ["ZASSET", "ZGENERICASSET"] {
        if has_column(c, t, "ZFILENAME")? {
            table = Some(t);
            break;
        }
    }
    let Some(table) = table else { return Ok(None) };
    for col in ["ZDIRECTORY", "ZTRASHEDSTATE", "ZCLOUDLOCALSTATE"] {
        if !has_column(c, table, col)? {
            return Ok(None);
        }
    }
    // Photos in shared albums are stored apart from the library's originals; leave them out.
    let shared = if has_column(c, table, "ZCLOUDBATCHPUBLISHDATE")? { " AND ZCLOUDBATCHPUBLISHDATE IS NULL" } else { "" };
    let sql = format!(
        "SELECT ZDIRECTORY, ZFILENAME FROM {table} WHERE ZTRASHEDSTATE = 0 AND ZCLOUDLOCALSTATE = 1 AND ZFILENAME IS NOT NULL AND ZDIRECTORY IS NOT NULL{shared}"
    );
    let mut st = c.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
    let originals = library.join("originals");
    let (mut only, mut total) = (0u64, 0u64);
    for row in rows {
        let (dir, name) = row.map_err(|e| e.to_string())?;
        total += 1;
        if !originals.join(&dir).join(&name).exists() {
            only += 1;
        }
    }
    Ok(Some((only, total)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A minimal Photos library: `assets` is (directory, filename, in iCloud, trashed, original on disk).
    pub(crate) fn fake_library(at: &Path, table: &str, assets: &[(&str, &str, bool, bool, bool)]) {
        fs::create_dir_all(at.join("database")).unwrap();
        let c = Connection::open(at.join("database/Photos.sqlite")).unwrap();
        c.execute_batch(&format!(
            "PRAGMA journal_mode=WAL; CREATE TABLE {table} (Z_PK INTEGER PRIMARY KEY, ZDIRECTORY VARCHAR, ZFILENAME VARCHAR, ZTRASHEDSTATE INTEGER, ZCLOUDLOCALSTATE INTEGER, ZCLOUDBATCHPUBLISHDATE TIMESTAMP);"
        ))
        .unwrap();
        for (d, f, cloud, trashed, local) in assets {
            c.execute(&format!("INSERT INTO {table} (ZDIRECTORY, ZFILENAME, ZTRASHEDSTATE, ZCLOUDLOCALSTATE) VALUES (?1, ?2, ?3, ?4)"), rusqlite::params![d, f, *trashed as i64, *cloud as i64]).unwrap();
            if *local {
                fs::create_dir_all(at.join("originals").join(d)).unwrap();
                fs::write(at.join("originals").join(d).join(f), b"jpeg").unwrap();
            }
        }
    }

    #[test]
    fn counts_icloud_originals_missing_from_the_library() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path().join("Photos Library.photoslibrary");
        fake_library(&lib, "ZASSET", &[
            ("A", "1.heic", true, false, true),   // in iCloud and here
            ("B", "2.heic", true, false, false),  // only in iCloud
            ("C", "3.heic", true, false, false),  // only in iCloud
            ("D", "4.heic", true, true, false),   // in the trash: ignored
            ("E", "5.heic", false, false, true),  // not in iCloud
        ]);
        let r = check_library(&lib).unwrap().unwrap();
        assert_eq!((r.icloud_only, r.in_icloud), (2, 3));
    }

    #[test]
    fn older_table_name_and_shared_albums() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path().join("Old.photoslibrary");
        fake_library(&lib, "ZGENERICASSET", &[("A", "1.jpg", true, false, false), ("B", "2.jpg", true, false, false)]);
        let c = Connection::open(lib.join("database/Photos.sqlite")).unwrap();
        c.execute("UPDATE ZGENERICASSET SET ZCLOUDBATCHPUBLISHDATE = 1 WHERE ZFILENAME = '2.jpg'", []).unwrap();
        drop(c);
        assert_eq!(check_library(&lib).unwrap().unwrap().icloud_only, 1, "shared-album photos aren't counted");
    }

    #[test]
    fn everything_downloaded_counts_zero() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path().join("P.photoslibrary");
        fake_library(&lib, "ZASSET", &[("A", "1.heic", true, false, true)]);
        assert_eq!(check_library(&lib).unwrap().unwrap().icloud_only, 0);
    }

    #[test]
    fn unknown_or_missing_database_is_not_checked() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path().join("Empty.photoslibrary");
        fs::create_dir_all(&lib).unwrap();
        assert_eq!(check_library(&lib).unwrap(), None);
        fs::create_dir_all(lib.join("database")).unwrap();
        Connection::open(lib.join("database/Photos.sqlite")).unwrap().execute_batch("CREATE TABLE OTHER (x)").unwrap();
        assert_eq!(check_library(&lib).unwrap(), None);
    }

    #[test]
    fn check_never_changes_the_library() {
        let t = tempfile::tempdir().unwrap();
        let lib = t.path().join("P.photoslibrary");
        fake_library(&lib, "ZASSET", &[("B", "2.heic", true, false, false)]);
        let db = lib.join("database/Photos.sqlite");
        let before = fs::read(&db).unwrap();
        check_library(&lib).unwrap();
        assert_eq!(fs::read(&db).unwrap(), before);
    }

    #[test]
    fn finds_libraries_below_a_folder_but_not_inside_one() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("Pictures/Photos Library.photoslibrary/inner.photoslibrary")).unwrap();
        fs::create_dir_all(t.path().join("Pictures/Other/Old.PhotosLibrary")).unwrap();
        fs::create_dir_all(t.path().join("Pictures/a/b/c/d/e/Deep.photoslibrary")).unwrap();
        let mut found: Vec<String> = find_libraries(t.path()).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        found.sort();
        assert_eq!(found, vec!["Old.PhotosLibrary", "Photos Library.photoslibrary"]);
        // A library chosen as the folder itself counts.
        assert_eq!(find_libraries(&t.path().join("Pictures/Photos Library.photoslibrary")).len(), 1);
    }

    #[test]
    fn warning_text_reads_well() {
        assert_eq!(warning_text(2140), "Photos is set to Optimize Mac Storage: 2,140 originals are only in iCloud and weren’t backed up");
        assert_eq!(warning_text(1), "Photos is set to Optimize Mac Storage: 1 original is only in iCloud and wasn’t backed up");
        assert!(warning_text(5).contains(WARNING_MARK));
    }
}
