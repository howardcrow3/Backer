// The Mac App Store edition (feature `mas`, macOS only) uses a small Objective-C layer for bookmarks, the login item and notifications.
#[path = "build_info.rs"]
mod build_info;

fn main() {
    build_info::emit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    println!("cargo:rerun-if-changed=native/mas.m");
    if std::env::var_os("CARGO_FEATURE_MAS").is_some() && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new().file("native/mas.m").flag("-fobjc-arc").flag("-fmodules").compile("backer_native");
        for f in ["Foundation", "AppKit", "ServiceManagement", "UserNotifications"] {
            println!("cargo:rustc-link-lib=framework={f}");
        }
    }
}
