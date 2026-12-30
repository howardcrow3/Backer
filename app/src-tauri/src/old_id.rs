//! Direct-download edition: carry the window's saved state over from the bundle ID used before 1.0.0.
//!
//! Up to 0.9.x the app's bundle ID was `com.backer.app`; from 1.0.0 it is `studio.turtlebox.backer`. Jobs, settings,
//! the license and saved passwords never depended on it, but the window's own storage (the light/dark theme choice)
//! sits in a folder named after it: `~/Library/WebKit/<id>` on macOS, `%LOCALAPPDATA%\<id>` (WebView2's EBWebView)
//! on Windows. At start, before any window exists, the old folder is copied to the new name once, if the new one is
//! not there yet. The old folder is left alone, so going back to 0.9.x still works.
use std::path::{Path, PathBuf};

pub const OLD_ID: &str = "com.backer.app";
pub const NEW_ID: &str = "studio.turtlebox.backer";

/// The folder holding the window's storage for a bundle ID, or None where there is none to move.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
fn webview_dir(id: &str) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join("Library/WebKit").join(id))
    } else if cfg!(windows) {
        let base = std::env::var_os("LOCALAPPDATA")?;
        Some(PathBuf::from(base).join(id))
    } else {
        None
    }
}

/// Copy the old window storage across, once. Best effort: a failure only means the theme starts at "system".
pub fn migrate() {
    if let (Some(old), Some(new)) = (webview_dir(OLD_ID), webview_dir(NEW_ID)) {
        let _ = copy_once(&old, &new);
    }
}

/// Copy `old` to `new` when `old` is a folder and `new` does not exist. The copy is built under a temporary name and
/// renamed into place, so an interrupted copy is tried again at the next start rather than left half done.
/// Returns whether anything was copied.
pub fn copy_once(old: &Path, new: &Path) -> std::io::Result<bool> {
    if new.exists() || !old.is_dir() {
        return Ok(false);
    }
    let tmp = new.with_file_name(format!("{}.migrating", new.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&tmp);
    copy_dir(old, &tmp)?;
    std::fs::rename(&tmp, new)?;
    Ok(true)
}

/// Files and folders only; links and anything else are skipped. Lock and socket files a running copy may hold are
/// not needed and are skipped if they can't be read.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let dest = to.join(entry.file_name());
        if kind.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else if kind.is_file() {
            let _ = std::fs::copy(entry.path(), &dest);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("backer-old-id-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copies_the_old_storage_once_and_keeps_the_original() {
        let d = scratch("copy");
        let old = d.join(OLD_ID);
        let new = d.join(NEW_ID);
        std::fs::create_dir_all(old.join("EBWebView/Default/Local Storage/leveldb")).unwrap();
        std::fs::write(old.join("EBWebView/Default/Local Storage/leveldb/000003.log"), b"backer.theme=dark").unwrap();

        assert!(copy_once(&old, &new).unwrap());
        assert_eq!(std::fs::read(new.join("EBWebView/Default/Local Storage/leveldb/000003.log")).unwrap(), b"backer.theme=dark");
        assert!(old.join("EBWebView/Default/Local Storage/leveldb/000003.log").exists(), "the old folder stays for a downgrade");
        assert!(!d.join(format!("{NEW_ID}.migrating")).exists());

        // Once the new folder exists, later starts leave it alone (the user may have changed the theme since).
        std::fs::write(new.join("EBWebView/Default/Local Storage/leveldb/000003.log"), b"backer.theme=light").unwrap();
        assert!(!copy_once(&old, &new).unwrap());
        assert_eq!(std::fs::read(new.join("EBWebView/Default/Local Storage/leveldb/000003.log")).unwrap(), b"backer.theme=light");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_to_do_on_a_fresh_install() {
        let d = scratch("fresh");
        assert!(!copy_once(&d.join(OLD_ID), &d.join(NEW_ID)).unwrap());
        assert!(!d.join(NEW_ID).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_half_finished_copy_is_redone() {
        let d = scratch("half");
        let old = d.join(OLD_ID);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a"), b"1").unwrap();
        let tmp = d.join(format!("{NEW_ID}.migrating"));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(tmp.join("junk"), b"x").unwrap();

        assert!(copy_once(&old, &d.join(NEW_ID)).unwrap());
        assert!(d.join(NEW_ID).join("a").exists());
        assert!(!d.join(NEW_ID).join("junk").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_new_id_matches_the_bundle_config() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], NEW_ID);
        let mas: serde_json::Value = serde_json::from_str(include_str!("../tauri.mas.conf.json")).unwrap();
        assert_eq!(mas["identifier"], NEW_ID);
    }
}
