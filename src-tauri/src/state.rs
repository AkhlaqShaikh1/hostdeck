//! App data (snippets, settings, tunnels, favorites…) as one JSON document.
//! Hosts are not stored here; they live in ~/.ssh/config.
use serde_json::Value;
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager};

const MAX_BYTES: usize = 4 * 1024 * 1024;

pub fn state_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("hostdeck.json"))
}

pub fn read(app: &AppHandle) -> Result<Value, String> {
    match fs::read_to_string(state_path(app)?) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|e| format!("hostdeck.json is corrupt: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Default::default())),
        Err(e) => Err(e.to_string()),
    }
}

/// Write via a temp file + rename so a crash never leaves a half-written file.
pub fn write(app: &AppHandle, state: &Value) -> Result<(), String> {
    if !state.is_object() {
        return Err("state must be an object".into());
    }
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    if text.len() > MAX_BYTES {
        return Err("state too large".into());
    }
    let path = state_path(app)?;
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn load_state(app: AppHandle) -> Result<Value, String> {
    read(&app)
}

#[tauri::command]
pub fn save_state(app: AppHandle, state: Value) -> Result<(), String> {
    write(&app, &state)
}
