//! App data (snippets, settings, tunnels, favorites, agent access…) as one JSON document.
//! Hosts are not stored here; they live in ~/.ssh/config.
//! The GUI and the `hostdeck mcp` process both use these paths, so they must not depend on Tauri.
use serde_json::Value;
use std::{fs, path::PathBuf};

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

pub fn state_path() -> PathBuf {
    config_dir().join("hostdeck.json")
}

pub fn read() -> Result<Value, String> {
    match fs::read_to_string(state_path()) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|e| format!("hostdeck.json is corrupt: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Default::default())),
        Err(e) => Err(e.to_string()),
    }
}

/// Write via a temp file + rename so a crash never leaves a half-written file.
pub fn write(state: &Value) -> Result<(), String> {
    if !state.is_object() {
        return Err("state must be an object".into());
    }
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    if text.len() > MAX_BYTES {
        return Err("state too large".into());
    }
    let path = state_path();
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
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
