//! OS-specific helpers. macOS is the target; the Linux branches exist so the agent builds and tests in CI.
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::Path;
#[cfg(unix)]
use std::process::Child;
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(unix)]
/// Peer's user id. Connections from other users are always refused.
pub fn peer_uid(s: &UnixStream) -> Option<u32> {
    #[cfg(target_os = "macos")]
    unsafe {
        let (mut uid, mut gid) = (0u32, 0u32);
        (libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) == 0).then_some(uid)
    }
    #[cfg(target_os = "linux")]
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let r = libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut _, &mut len);
        (r == 0).then_some(cred.uid)
    }
}

#[cfg(unix)]
pub fn peer_pid(s: &UnixStream) -> Option<i32> {
    #[cfg(target_os = "macos")]
    unsafe {
        const LOCAL_PEERPID: libc::c_int = 0x002;
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let r = libc::getsockopt(s.as_raw_fd(), 0 /* SOL_LOCAL */, LOCAL_PEERPID, &mut pid as *mut _ as *mut _, &mut len);
        (r == 0).then_some(pid)
    }
    #[cfg(target_os = "linux")]
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let r = libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut _, &mut len);
        (r == 0).then_some(cred.pid)
    }
}

#[cfg(unix)]
pub fn my_uid() -> u32 {
    unsafe { libc::geteuid() }
}

/// Stable identity of the program on the other end of the connection, and a display name.
/// macOS: the code-signing designated requirement (pins the signer, not just the path).
/// Linux (development): the executable path. Windows, or when the OS cannot tell us the process:
/// one shared "unverified" identity, so approving it approves every local program that holds the
/// connection token. Authenticode-based identity for Windows is future work.
pub fn client_identity(pid: Option<i32>) -> (String, String) {
    let unknown = || ("unverified-client".to_string(), "unknown program".to_string());
    let Some(pid) = pid else { return unknown() };
    // Assistants reach us through our own `mcp-bridge` command. The program to approve is the one
    // that launched the bridge, not the bridge. The parent comes from the OS, so a program cannot claim
    // to be someone else; the worst it can do is launch the bridge itself and be asked about as itself.
    let pid = match (exe_of(pid), std::env::current_exe().ok()) {
        (Some(a), Some(b)) if a == b => parent_of(pid).filter(|p| *p > 1).unwrap_or(pid),
        _ => pid,
    };
    let Some(path) = exe_of(pid) else { return unknown() };
    let path = path.display().to_string();
    let name = Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "unknown".into());
    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/codesign").args(["-d", "-r-", &path]).output().ok();
        let req = out.and_then(|o| {
            let t = String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout);
            t.lines().find(|l| l.contains("designated =>")).map(|l| l.trim().to_string())
        });
        return (req.unwrap_or_else(|| format!("unsigned:{path}")), name);
    }
    #[allow(unreachable_code)]
    (format!("unsigned:{path}"), name)
}

/// Path of the program running as `pid` (unix only; on Windows the OS does not tell us who is on a TCP port).
fn exe_of(pid: i32) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; 4096];
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr() as *mut _, buf.len() as u32) };
        return (n > 0).then(|| std::path::PathBuf::from(String::from_utf8_lossy(&buf[..n as usize]).to_string()));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        return std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    }
    #[allow(unreachable_code)]
    {
        let _ = pid;
        None
    }
}

fn parent_of(pid: i32) -> Option<i32> {
    #[cfg(unix)]
    {
        let o = std::process::Command::new("/bin/ps").args(["-o", "ppid=", "-p", &pid.to_string()]).output().ok()?;
        return String::from_utf8_lossy(&o.stdout).trim().parse().ok();
    }
    #[allow(unreachable_code)]
    {
        let _ = pid;
        None
    }
}

/// Keep the computer awake while a backup runs. Dropping the guard releases it.
/// macOS: `caffeinate`. Windows: a thread holding ES_SYSTEM_REQUIRED. Elsewhere: nothing.
#[cfg(unix)]
pub struct AwakeGuard(Option<Child>, #[allow(dead_code)] u32);
#[cfg(windows)]
pub struct AwakeGuard(Option<(std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>)>);

#[cfg(unix)]
impl AwakeGuard {
    pub fn new() -> Self {
        // Mac App Store edition: an IOKit power assertion (what caffeinate -i does), no helper program.
        #[cfg(all(target_os = "macos", feature = "mas"))]
        {
            return Self(None, iokit::prevent_idle_sleep());
        }
        #[cfg(all(target_os = "macos", not(feature = "mas")))]
        {
            let child = Command::new("/usr/bin/caffeinate").args(["-i", "-w", &std::process::id().to_string()]).spawn().ok();
            return Self(child, 0);
        }
        #[allow(unreachable_code)]
        Self(None, 0)
    }
}
#[cfg(unix)]
impl Drop for AwakeGuard {
    fn drop(&mut self) {
        if let Some(c) = &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
        #[cfg(all(target_os = "macos", feature = "mas"))]
        if self.1 != 0 {
            iokit::release(self.1);
        }
    }
}

/// Power assertions without launching a program (needed inside the App Sandbox).
#[cfg(all(target_os = "macos", feature = "mas"))]
mod iokit {
    use std::os::raw::{c_char, c_void};
    type CFStringRef = *const c_void;
    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
    const LEVEL_ON: u32 = 255; // kIOPMAssertionLevelOn
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, enc: u32) -> CFStringRef;
        fn CFRelease(r: *const c_void);
    }
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }
    /// Stops idle sleep until `release`. Returns 0 when the assertion could not be made.
    pub fn prevent_idle_sleep() -> u32 {
        let mut id = 0u32;
        unsafe {
            let kind = CFStringCreateWithCString(std::ptr::null(), c"PreventUserIdleSystemSleep".as_ptr(), UTF8);
            let name = CFStringCreateWithCString(std::ptr::null(), c"Backer is backing up".as_ptr(), UTF8);
            let r = IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut id);
            CFRelease(kind);
            CFRelease(name);
            if r != 0 { return 0; }
        }
        id
    }
    pub fn release(id: u32) {
        unsafe { IOPMAssertionRelease(id) };
    }
}

#[cfg(windows)]
impl AwakeGuard {
    pub fn new() -> Self {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        // The execution state belongs to the calling thread, so a dedicated thread holds it until dropped.
        let h = std::thread::spawn(move || {
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let _ = rx.recv();
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        Self(Some((tx, h)))
    }
}
#[cfg(windows)]
impl Drop for AwakeGuard {
    fn drop(&mut self) {
        if let Some((tx, h)) = self.0.take() {
            let _ = tx.send(());
            let _ = h.join();
        }
    }
}

impl Default for AwakeGuard {
    fn default() -> Self {
        Self::new()
    }
}

/// Ask macOS to mount a share (it shows the usual Keychain-backed sign-in), then wait for the folder to appear.
pub fn mount_share(url: &str, expect_path: &Path, wait_secs: u64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("/usr/bin/open").arg(url).status().map_err(|e| e.to_string())?;
        for _ in 0..wait_secs {
            if expect_path.is_dir() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        return Err(format!("{} did not appear after mounting {url}", expect_path.display()));
    }
    #[allow(unreachable_code)]
    {
        let _ = (url, wait_secs);
        if expect_path.is_dir() { Ok(()) } else { Err("mounting is only implemented on macOS".into()) }
    }
}

/// LaunchAgent property list for the background agent.
pub fn launch_agent_plist(label: &str, exe: &Path, log_dir: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>{log}/agent.log</string>
  <key>StandardErrorPath</key><string>{log}/agent.err</string>
</dict></plist>
"#,
        exe = exe.display(),
        log = log_dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plist_mentions_label_and_exe() {
        let p = launch_agent_plist("com.example.backer", Path::new("/Applications/x/agent"), Path::new("/tmp"));
        assert!(p.contains("com.example.backer") && p.contains("/Applications/x/agent") && p.contains("KeepAlive"));
        // A clean exit (the tray's "Quit and stop backups") must not be restarted; only crashes are.
        assert!(p.contains("<key>SuccessfulExit</key><false/>"));
    }
}

/// The operating system's name and version for Settings, About (for example "macOS 15.1" or "Windows 10.0.26100").
#[cfg(target_os = "macos")]
pub fn os_version() -> String {
    // World-readable, also from inside the App Store sandbox.
    let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").unwrap_or_default();
    format!("macOS {}", plist_string(&plist, "ProductVersion").unwrap_or_default()).trim().to_string()
}

#[cfg(windows)]
pub fn os_version() -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // "Microsoft Windows [Version 10.0.26100.2314]"
    let out = std::process::Command::new("cmd").args(["/C", "ver"]).creation_flags(CREATE_NO_WINDOW).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    windows_version(&out)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn os_version() -> String {
    let text = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_string()).unwrap_or_else(|| std::env::consts::OS.to_string())
}

/// The text of `<string>` that follows `<key>name</key>` in an XML property list.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn plist_string(plist: &str, name: &str) -> Option<String> {
    let after = &plist[plist.find(&format!("<key>{name}</key>"))?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    Some(after[start..start + end].trim().to_string())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_version(ver_output: &str) -> String {
    let v = ver_output.split("Version").nth(1).map(|s| s.trim_matches(|c: char| !c.is_ascii_digit() && c != '.').to_string()).unwrap_or_default();
    if v.is_empty() { "Windows".into() } else { format!("Windows {v}") }
}

#[cfg(test)]
mod os_version_tests {
    use super::*;

    #[test]
    fn reads_the_macos_version_from_the_plist() {
        let p = "<dict>\n\t<key>ProductName</key>\n\t<string>macOS</string>\n\t<key>ProductVersion</key>\n\t<string>15.1.1</string>\n</dict>";
        assert_eq!(plist_string(p, "ProductVersion").as_deref(), Some("15.1.1"));
        assert_eq!(plist_string(p, "Missing"), None);
    }

    #[test]
    fn reads_the_windows_version_from_ver() {
        assert_eq!(windows_version("\r\nMicrosoft Windows [Version 10.0.26100.2314]\r\n"), "Windows 10.0.26100.2314");
        assert_eq!(windows_version(""), "Windows");
    }

    #[test]
    fn always_names_the_system() {
        assert!(!os_version().is_empty());
    }
}
