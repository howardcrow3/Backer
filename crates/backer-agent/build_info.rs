// Shared by the build scripts of the background agent and the app, so both carry the same version, build number and
// commit. Settings, About shows both and warns when they differ (an agent left over from another install).
// The version comes from app/src-tauri/tauri.conf.json, which the release build sets from the tag before compiling.
use std::path::Path;
use std::process::Command;

pub fn emit(repo_root: &Path) {
    let conf = repo_root.join("app/src-tauri/tauri.conf.json");
    println!("cargo:rerun-if-changed={}", conf.display());
    for v in ["GITHUB_RUN_NUMBER", "GITHUB_SHA", "BACKER_BUILD"] {
        println!("cargo:rerun-if-env-changed={v}");
    }
    let version = std::fs::read_to_string(&conf)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|c| c["version"].as_str().map(str::to_string))
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    // CI's run number is the build number; local builds say "dev".
    let build = std::env::var("BACKER_BUILD").or_else(|_| std::env::var("GITHUB_RUN_NUMBER")).unwrap_or_else(|_| "dev".into());
    let commit = std::env::var("GITHUB_SHA")
        .ok()
        .or_else(|| {
            let o = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(repo_root).output().ok()?;
            o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })
        .map(|s| s.chars().take(7).collect::<String>())
        .unwrap_or_default();
    println!("cargo:rustc-env=BACKER_VERSION={version}");
    println!("cargo:rustc-env=BACKER_BUILD={build}");
    println!("cargo:rustc-env=BACKER_COMMIT={commit}");
}
