#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod pty;
mod sftp;
mod sshconfig;
mod state;
mod sync;
mod tools;

use sshconfig::Host;
use tauri::{AppHandle, Manager};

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

/// Folders the UI may reveal in the file manager.
#[tauri::command]
fn paths(app: AppHandle) -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({
        "sshDir": sshconfig::ssh_dir(),
        "sshConfig": sshconfig::path(),
        "logs": pty::logs_dir(&app)?,
        "state": state::state_path(&app)?,
    }))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(pty::Sessions::default())
        .manage(tools::Tunnels::default())
        .manage(sftp::Sftps::default())
        .manage(sync::SyncKey::default())
        .invoke_handler(tauri::generate_handler![
            list_hosts,
            save_host,
            delete_host,
            paths,
            pty::open_session,
            pty::open_local,
            pty::keygen_session,
            pty::copy_id_session,
            pty::write_session,
            pty::resize_session,
            pty::close_session,
            pty::start_log,
            pty::stop_log,
            state::load_state,
            state::save_state,
            tools::list_keys,
            tools::read_public_key,
            tools::list_known_hosts,
            tools::remove_known_host,
            tools::import_putty,
            tools::start_tunnel,
            tools::stop_tunnel,
            sftp::sftp_open,
            sftp::sftp_close,
            sftp::sftp_list,
            sftp::sftp_realpath,
            sftp::sftp_mkdir,
            sftp::sftp_rename,
            sftp::sftp_remove,
            sftp::sftp_download,
            sftp::sftp_upload,
            sftp::local_home,
            sftp::local_list,
            sftp::local_parent,
            sftp::local_join,
            sync::sync_unlock,
            sync::sync_lock,
            sync::sync_push,
            sync::sync_pull,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Hostdeck")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<tools::Tunnels>().stop_all();
            }
        });
}
