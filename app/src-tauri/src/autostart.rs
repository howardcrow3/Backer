//! Direct-download edition: open the tray app (icon only, no window) at login, so people can see Backer is running.
//! On by default; the Settings page can turn it off. The background agent has its own login start and runs either way.
//!
//! macOS: a per-user LaunchAgent that starts the app with `--hidden`. Windows: the per-user `Run` registry value.
//! The choice is kept as a marker file in the data folder (present = turned off), and the registration is written
//! again at every start, so it follows the app if it moves and comes back for people who upgrade.
//! The pure parts (no Tauri types) are tested on their own.
use std::path::Path;

/// Argument the login start passes: show only the tray icon.
pub const HIDDEN_ARG: &str = "--hidden";
/// Present in the data folder when the user turned the login start off.
pub const OFF_MARKER: &str = "login-start-off";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const MAC_LABEL: &str = "studio.turtlebox.backer.login";
/// The label used before 1.0.0, when the app's bundle ID was com.backer.app. Its file is removed so upgraded
/// installs don't start twice at login.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const OLD_MAC_LABELS: &[&str] = &["com.backer.app.login"];
#[cfg_attr(not(windows), allow(dead_code))]
pub const WIN_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(not(windows), allow(dead_code))]
pub const WIN_VALUE: &str = "Backer";

/// Was this copy started by the login start?
pub fn started_hidden<I: IntoIterator<Item = S>, S: AsRef<str>>(args: I) -> bool {
    args.into_iter().any(|a| a.as_ref() == HIDDEN_ARG)
}

/// Has the user left the login start on (the default)?
pub fn wanted(data_dir: &Path) -> bool {
    !data_dir.join(OFF_MARKER).exists()
}

pub fn set_wanted(data_dir: &Path, on: bool) -> std::io::Result<()> {
    let marker = data_dir.join(OFF_MARKER);
    if on {
        match std::fs::remove_file(marker) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        std::fs::create_dir_all(data_dir)?;
        std::fs::write(marker, b"")
    }
}

/// A copy run from the disk image or from a quarantine copy macOS made (App Translocation) would be gone by the next
/// login, so it is not registered.
pub fn fit_for_login(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    !(s.starts_with("/Volumes/") || s.contains("/AppTranslocation/"))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn mac_plist(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>{arg}</string></array>
  <key>RunAtLoad</key><true/>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#,
        label = MAC_LABEL,
        exe = xml_escape(&exe.display().to_string()),
        arg = HIDDEN_ARG
    )
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The command line Windows runs at login.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_run_value(exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), HIDDEN_ARG)
}

#[cfg(target_os = "macos")]
fn plist_path() -> std::path::PathBuf {
    label_plist_path(MAC_LABEL)
}

#[cfg(target_os = "macos")]
fn label_plist_path(label: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(format!("Library/LaunchAgents/{label}.plist"))
}

/// Remove login starts written under an earlier label. Only read at the next login, so deleting the file is enough.
#[cfg(target_os = "macos")]
fn remove_old_labels() {
    for label in OLD_MAC_LABELS {
        let _ = std::fs::remove_file(label_plist_path(label));
    }
}

/// Write the registration for this program file. It is only read at the next login (nothing is started now).
#[cfg(target_os = "macos")]
pub fn register(exe: &Path) -> Result<(), String> {
    remove_old_labels();
    let path = plist_path();
    let plist = mac_plist(exe);
    if std::fs::read_to_string(&path).is_ok_and(|old| old == plist) {
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&path, plist).map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
pub fn unregister() -> Result<(), String> {
    remove_old_labels();
    match std::fs::remove_file(plist_path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
pub fn registered() -> bool {
    plist_path().exists()
}

#[cfg(windows)]
fn reg(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(windows)]
pub fn register(exe: &Path) -> Result<(), String> {
    let value = windows_run_value(exe);
    if reg(&["add", WIN_RUN_KEY, "/v", WIN_VALUE, "/t", "REG_SZ", "/d", &value, "/f"]) {
        Ok(())
    } else {
        Err("Windows would not save the login setting.".into())
    }
}

#[cfg(windows)]
pub fn unregister() -> Result<(), String> {
    if !registered() || reg(&["delete", WIN_RUN_KEY, "/v", WIN_VALUE, "/f"]) {
        Ok(())
    } else {
        Err("Windows would not change the login setting.".into())
    }
}

#[cfg(windows)]
pub fn registered() -> bool {
    reg(&["query", WIN_RUN_KEY, "/v", WIN_VALUE])
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn register(_exe: &Path) -> Result<(), String> {
    Err("Not available on this system.".into())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn unregister() -> Result<(), String> {
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn registered() -> bool {
    false
}

/// Make the registration match the user's choice. Called at every start and when the setting changes.
pub fn sync(data_dir: &Path) -> Result<(), String> {
    if !wanted(data_dir) {
        return unregister();
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if !fit_for_login(&exe) {
        return Err("Move Backer to your Applications folder first, then open it from there.".into());
    }
    register(&exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn hidden_only_with_the_flag() {
        assert!(started_hidden(["/Applications/Backer.app/Contents/MacOS/Backer", "--hidden"]));
        assert!(!started_hidden(["Backer.exe"]));
        assert!(!started_hidden(["Backer.exe", "backer://open"]));
    }

    #[test]
    fn on_by_default_and_remembers_off() {
        let dir = std::env::temp_dir().join(format!("backer-autostart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(wanted(&dir), "a fresh install starts at login");
        set_wanted(&dir, false).unwrap();
        assert!(!wanted(&dir));
        set_wanted(&dir, false).unwrap();
        set_wanted(&dir, true).unwrap();
        assert!(wanted(&dir));
        set_wanted(&dir, true).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_image_and_translocated_copies_are_not_registered() {
        assert!(fit_for_login(Path::new("/Applications/Backer.app/Contents/MacOS/Backer")));
        assert!(fit_for_login(Path::new(r"C:\Program Files\Backer\Backer.exe")));
        assert!(!fit_for_login(Path::new("/Volumes/Backer/Backer.app/Contents/MacOS/Backer")));
        assert!(!fit_for_login(Path::new("/private/var/folders/x/T/AppTranslocation/ABC/d/Backer.app/Contents/MacOS/Backer")));
    }

    #[test]
    fn plist_starts_the_app_hidden() {
        let p = mac_plist(&PathBuf::from("/Applications/Backer & Co.app/Contents/MacOS/Backer"));
        assert!(p.contains("<string>studio.turtlebox.backer.login</string>"));
        assert!(!OLD_MAC_LABELS.contains(&MAC_LABEL), "the current label must never be removed as an old one");
        assert!(p.contains("<string>/Applications/Backer &amp; Co.app/Contents/MacOS/Backer</string><string>--hidden</string>"));
        assert!(p.contains("<key>RunAtLoad</key><true/>"));
        assert!(!p.contains("KeepAlive"), "quitting from the tray must stay quit");
    }

    #[test]
    fn windows_value_quotes_the_path() {
        assert_eq!(windows_run_value(Path::new(r"C:\Program Files\Backer\Backer.exe")), r#""C:\Program Files\Backer\Backer.exe" --hidden"#);
    }
}
