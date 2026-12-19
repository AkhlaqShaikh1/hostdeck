#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;
mod mcp;
mod pty;
mod sftp;
mod sshconfig;
mod state;
mod sync;
mod tools;
mod update;

use sshconfig::Host;
use tauri::{AppHandle, Manager};

/// WKWebView on macOS rejects navigator.clipboard.readText(), so read it with pbpaste there.
/// Elsewhere this errors and the frontend falls back to the web clipboard API.
#[tauri::command]
fn read_clipboard() -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("unsupported".into());
    }
    let out = std::process::Command::new("pbpaste").output().map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[tauri::command]
fn list_hosts() -> Result<Vec<Host>, String> {
    sshconfig::list(&sshconfig::path()).map_err(|e| e.to_string())
}

/// Separate from list_hosts: starting a cold WSL distro can take seconds.
#[tauri::command]
async fn list_wsl_hosts() -> Vec<Host> {
    tauri::async_runtime::spawn_blocking(tools::list_wsl_hosts)
        .await
        .unwrap_or_default()
}

#[tauri::command]
fn save_host(original: Option<String>, host: Host) -> Result<(), String> {
    sshconfig::save(&sshconfig::path(), original.as_deref(), &host)
}

#[tauri::command]
fn delete_host(alias: String) -> Result<(), String> {
    sshconfig::delete(&sshconfig::path(), &alias)
}

/// Newest-first entries from the AI agent activity log.
#[tauri::command]
fn agent_log(limit: usize) -> Vec<serde_json::Value> {
    db::open(&state::config_dir())
        .and_then(|c| db::read_log(&c, limit.min(500)))
        .unwrap_or_default()
}

/// Folders and files the UI may show or reveal.
#[tauri::command]
fn paths(app: AppHandle) -> Result<serde_json::Value, String> {
    let agent_folder = mcp::default_agent_folder();
    let _ = std::fs::create_dir_all(&agent_folder);
    Ok(serde_json::json!({
        "sshDir": sshconfig::ssh_dir(),
        "sshConfig": sshconfig::path(),
        "logs": pty::logs_dir(&app)?,
                "database": state::db_path(),
        "agentFolder": agent_folder,
        "exe": std::env::current_exe().map_err(|e| e.to_string())?,
    }))
}

fn main() {
    // `hostdeck mcp`: run as an MCP server for AI agents instead of opening the window
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        std::process::exit(mcp::run());
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(pty::Sessions::default())
        .manage(tools::Tunnels::default())
        .manage(sftp::Sftps::default())
        .manage(sync::SyncKey::default())
        .invoke_handler(tauri::generate_handler![
            read_clipboard,
            list_hosts,
            list_wsl_hosts,
            save_host,
            delete_host,
            paths,
            agent_log,
            pty::open_session,
            pty::open_local,
            pty::keygen_session,
            pty::copy_id_session,
            pty::write_session,
            pty::resize_session,
            pty::close_session,
            pty::start_log,
            pty::stop_log,
            pty::agent_requests,
            pty::agent_request_deny,
            pty::agent_request_run,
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
            update::self_update,
            update::restart_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Hostdeck")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<tools::Tunnels>().stop_all();
            }
        });
}
