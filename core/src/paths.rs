//! Platform storage locations.
//!
//! On Android the shell calls [`init`] with the app's private `filesDir`.
//! Desktop builds and tests fall back to `SUPBOOSTER_HOME` or the current
//! directory.

use std::path::PathBuf;
use std::sync::OnceLock;

static BASE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Sets the storage root. Only the first call wins; Android calls this before
/// any configuration or log file is touched.
pub fn init(base: PathBuf) {
    let _ = BASE_DIR.set(base);
}

fn fallback_base() -> PathBuf {
    std::env::var_os("SUPBOOSTER_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn base_dir() -> PathBuf {
    BASE_DIR.get().cloned().unwrap_or_else(fallback_base)
}

/// Configuration, accounts and the credential key.
pub fn config_dir() -> PathBuf {
    base_dir().join("config")
}

/// Regenerable data: logs, inventory and price caches.
pub fn data_dir() -> PathBuf {
    base_dir().join("data")
}

pub fn ensure_config_dir() -> PathBuf {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn ensure_data_dir() -> PathBuf {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}
