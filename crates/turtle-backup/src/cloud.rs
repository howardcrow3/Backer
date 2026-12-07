//! Is a folder synced to a cloud service? Used to warn (and, in an app with a local-only mode,
//! to say that mode no longer holds) when backups would leave the computer.
use std::path::Path;

/// Path pieces that mark a folder synced by a cloud service, and the service's name. Matched
/// against whole path components, case-insensitively, so "Dropbox Notes" doesn't count.
const COMPONENTS: [(&str, &str); 9] = [
    ("Mobile Documents", "iCloud Drive"),
    ("iCloudDrive", "iCloud Drive"),
    ("iCloud Drive", "iCloud Drive"),
    ("Dropbox", "Dropbox"),
    ("OneDrive", "OneDrive"),
    ("Google Drive", "Google Drive"),
    ("My Drive", "Google Drive"),
    ("Box", "Box"),
    ("Box Sync", "Box"),
];

/// The cloud service syncing `folder`, if any. A best guess from the path: macOS keeps
/// providers under `~/Library/CloudStorage/<Provider>-<account>` and iCloud under
/// `~/Library/Mobile Documents`; Windows and older clients use a folder named after the service
/// in the home folder (`OneDrive - Company` included).
pub fn cloud_service(folder: &Path) -> Option<&'static str> {
    let parts: Vec<String> = folder
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .map(str::to_string)
        .collect();
    for (i, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        // macOS File Provider: ~/Library/CloudStorage/Dropbox, OneDrive-Personal, GoogleDrive-x@y.
        if i > 0 && parts[i - 1].eq_ignore_ascii_case("CloudStorage") {
            return Some(match () {
                _ if lower.starts_with("dropbox") => "Dropbox",
                _ if lower.starts_with("onedrive") => "OneDrive",
                _ if lower.starts_with("googledrive") || lower.starts_with("google drive") => {
                    "Google Drive"
                }
                _ if lower.starts_with("box") => "Box",
                _ if lower.starts_with("icloud") => "iCloud Drive",
                _ => "a cloud storage service",
            });
        }
        for (name, service) in COMPONENTS {
            let n = name.to_ascii_lowercase();
            // "OneDrive - Contoso" is OneDrive for work.
            if lower == n || lower.starts_with(&format!("{n} - ")) {
                return Some(service);
            }
        }
    }
    None
}
