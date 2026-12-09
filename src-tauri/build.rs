/// The app's own commands. Declaring them here turns on the permission check for all of them:
/// a window only calls the ones its capability allows (`capabilities/*.json`), and a command
/// left out of this list cannot be called by any window.
const APP_COMMANDS: &[&str] = include!("app-commands.rs");

fn main() {
    println!("cargo:rerun-if-changed=app-commands.rs");
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
