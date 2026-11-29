#[path = "../../crates/backer-agent/build_info.rs"]
mod build_info;

fn main() {
    build_info::emit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    tauri_build::build()
}
