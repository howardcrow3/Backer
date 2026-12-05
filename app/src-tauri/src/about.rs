//! Settings, About: what this copy of Backer is, and the links people need when something goes wrong.
//! Every address is built into the app; the page only names which one to open.

/// Version, build number and commit of this app (the agent reports its own through `agent_info`).
#[tauri::command]
pub fn app_info() -> serde_json::Value {
    serde_json::json!({
        "version": env!("BACKER_VERSION"),
        "build": env!("BACKER_BUILD"),
        "commit": env!("BACKER_COMMIT"),
        "edition": if cfg!(feature = "mas") { "store" } else { "direct" },
        "arch": std::env::consts::ARCH,
    })
}

/// The pages About links to.
pub fn link_url(which: &str) -> Option<&'static str> {
    Some(match which {
        "notes" => "https://turtlebox.studio/backer/notes.html",
        "website" => "https://turtlebox.studio/backer/",
        "support" => "mailto:info@turtlebox.studio?subject=Backer%20support",
        "privacy" => "https://turtlebox.studio/privacy.html",
        "usage" => "https://turtlebox.studio/privacy.html#usage",
        "terms" => "https://turtlebox.studio/terms.html",
        "account" if !cfg!(feature = "mas") => "https://turtlebox.studio/account",
        _ => return None,
    })
}

#[tauri::command]
pub fn open_link(which: String) -> Result<(), String> {
    let url = link_url(&which).ok_or("Unknown link.")?;
    open_external(url)
}

/// Shows the folder that holds Backer's settings, history and service log.
#[tauri::command]
pub fn open_data_folder() -> Result<(), String> {
    crate::usage::mark("backer.about.data_folder", backer_license::usage::Signal::Used);
    let dir = crate::data_folder();
    #[cfg(all(feature = "mas", target_os = "macos"))]
    return if backer_agent::native::open_path(&dir.display().to_string()) { Ok(()) } else { Err("Finder could not open the folder.".into()) };
    #[allow(unreachable_code)]
    spawn_opener(dir.as_os_str())
}

/// Opens a web page or an email with the user's default app.
pub fn open_external(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("mailto:")) {
        return Err("That address can't be opened.".into());
    }
    #[cfg(all(feature = "mas", target_os = "macos"))]
    return if backer_agent::native::open_url(url) { Ok(()) } else { Err("macOS could not open the page.".into()) };
    #[allow(unreachable_code)]
    spawn_opener(std::ffi::OsStr::new(url))
}

#[allow(dead_code)]
fn spawn_opener(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let r = {
        use std::os::windows::process::CommandExt;
        // explorer opens folders, web pages and mailto: links with the user's default app, without a console window.
        std::process::Command::new("explorer").arg(target).creation_flags(0x0800_0000).spawn()
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open").arg(target).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_link_is_a_fixed_web_or_mail_address() {
        for w in ["notes", "website", "support", "privacy"] {
            let u = link_url(w).unwrap();
            assert!(u.starts_with("https://turtlebox.studio/") || u.starts_with("mailto:"), "{u}");
        }
        assert_eq!(link_url("https://evil.example"), None);
        assert!(open_external("file:///etc/passwd").is_err());
    }

    #[test]
    fn app_info_names_version_and_build() {
        let i = app_info();
        assert!(!i["version"].as_str().unwrap().is_empty());
        assert!(!i["build"].as_str().unwrap().is_empty());
    }
}
