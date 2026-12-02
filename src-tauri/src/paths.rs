use std::path::PathBuf;
use std::sync::OnceLock;

static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Stores the platform-provided writable app data directory (critical on Android/iOS
/// where `dirs::config_dir()` and `dirs::document_dir()` return `None`).
pub fn init_app_data_dir(dir: PathBuf) {
    let _ = APP_DATA_DIR.set(dir);
}

/// Directory for app metadata (`registry.json`, `cloud_tokens.dat`, `hello_slots.json`).
/// On desktop, keeps the exact existing `%APPDATA%\ANote` path for full backwards compatibility.
pub fn app_config_dir() -> PathBuf {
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
pub fn default_vaults_dir() -> PathBuf {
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
