use std::path::PathBuf;
use std::sync::OnceLock;

static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Stores the platform-provided writable app data directory (critical on Android/iOS
/// where `dirs::config_dir()` and `dirs::document_dir()` return `None`).
pub fn init_app_data_dir(dir: PathBuf) {
    let _ = APP_DATA_DIR.set(dir);
}

/// Debug builds only: a non-empty environment variable replaces a directory, so a development
/// copy can run on a separate test profile without touching the real vaults and accounts.
/// Release builds never read these variables.
#[cfg(debug_assertions)]
fn debug_dir_override(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Directory for app metadata (`registry.json`, `cloud_tokens.dat`, `hello_slots.json`).
/// On desktop, keeps the exact existing `%APPDATA%\ANote` path for full backwards compatibility.
/// Debug builds honour `ANOTE_CONFIG_DIR`.
pub fn app_config_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(dir) = debug_dir_override("ANOTE_CONFIG_DIR") {
        return dir;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        if let Some(dir) = APP_DATA_DIR.get() {
            return dir.join("ANote");
        }
    }
    dirs::config_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ANote")
}

/// Default root directory where newly created or imported vaults are stored.
/// On desktop, keeps `Documents\A Note`. On mobile, uses private app storage `files/vaults`.
/// Debug builds honour `ANOTE_VAULTS_DIR`.
pub fn default_vaults_dir() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(dir) = debug_dir_override("ANOTE_VAULTS_DIR") {
        return dir;
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        if let Some(dir) = APP_DATA_DIR.get() {
            return dir.join("vaults");
        }
    }
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("A Note")
}
