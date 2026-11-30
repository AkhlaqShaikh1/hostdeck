#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod pty;
mod sshconfig;

use sshconfig::Host;

#[tauri::command]
fn list_hosts() -> Result<Vec<Host>, String> {
    sshconfig::list(&sshconfig::path()).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_host(original: Option<String>, host: Host) -> Result<(), String> {
    sshconfig::save(&sshconfig::path(), original.as_deref(), &host)
}

#[tauri::command]
fn delete_host(alias: String) -> Result<(), String> {
    sshconfig::delete(&sshconfig::path(), &alias)
}

fn main() {
    tauri::Builder::default()
        .manage(pty::Sessions::default())
        .invoke_handler(tauri::generate_handler![
            list_hosts,
            save_host,
            delete_host,
            pty::open_session,
            pty::write_session,
            pty::resize_session,
            pty::close_session
        ])
        .run(tauri::generate_context!())
        .expect("error while running Hostdeck");
}
