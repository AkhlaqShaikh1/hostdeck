//! App data (snippets, settings, tunnels, favorites, agent access…) in SQLite (`hostdeck.db`).
//! Hosts are not stored here; they live in ~/.ssh/config.
//! The GUI and the `hostdeck mcp` process both use these paths, so they must not depend on Tauri.
use crate::db;
use serde_json::Value;
use std::path::PathBuf;

const MAX_BYTES: usize = 4 * 1024 * 1024;
const IDENTIFIER: &str = "dev.local.hostdeck"; // must match tauri.conf.json `identifier`

/// Same folder Tauri's `app_config_dir()` resolves to on each platform.
/// `HOSTDECK_CONFIG_DIR` overrides it (tests, portable installs).
pub fn config_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if let Some(dir) = env("HOSTDECK_CONFIG_DIR") {
        return dir;
    }
    let base = if cfg!(windows) {
        env("APPDATA").unwrap_or_else(|| crate::sshconfig::home().join("AppData").join("Roaming"))
    } else if cfg!(target_os = "macos") {
        crate::sshconfig::home()
            .join("Library")
            .join("Application Support")
    } else {
        env("XDG_CONFIG_HOME").unwrap_or_else(|| crate::sshconfig::home().join(".config"))
    };
    base.join(IDENTIFIER)
}

pub fn db_path() -> PathBuf {
    config_dir().join("hostdeck.db")
}

pub fn read() -> Result<Value, String> {
    db::read(&db::open(&config_dir())?)
}

pub fn write(state: &Value) -> Result<(), String> {
    if !state.is_object() {
        return Err("state must be an object".into());
    }
    if state.to_string().len() > MAX_BYTES {
        return Err("state too large".into());
    }
    db::write(&mut db::open(&config_dir())?, state)
}

#[tauri::command]
pub fn load_state() -> Result<Value, String> {
    read()
}

#[tauri::command]
pub fn save_state(state: Value) -> Result<(), String> {
    write(&state)
}

#[cfg(test)]
mod tests {
    #[test]
    fn identifier_matches_tauri_conf() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], super::IDENTIFIER);
    }
}
