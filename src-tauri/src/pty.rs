//! Terminal sessions: a child process (ssh, a local shell, ssh-keygen…) in a PTY,
//! with output streamed to the UI as raw bytes over a per-session IPC channel (no JSON
//! encoding of terminal data) and optionally logged to a file.
use crate::sshconfig;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
};
use tauri::{
    ipc::{Channel, InvokeResponseBody},
    AppHandle, Emitter, Manager, State,
};

type Log = Arc<Mutex<Option<File>>>;

struct Session {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    log: Log,
}

#[derive(Default)]
pub struct Sessions {
    map: Mutex<HashMap<u32, Session>>,
    next: AtomicU32,
}

#[derive(Serialize, Clone)]
struct Exit {
    id: u32,
    code: u32,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn spawn(
    app: AppHandle,
    state: &Sessions,
    mut cmd: CommandBuilder,
    cols: u16,
    rows: u16,
    out: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    cmd.env("TERM", "xterm-256color");
    let pair = native_pty_system().openpty(size(cols, rows)).map_err(err)?;
    let mut child = pair.slave.spawn_command(cmd).map_err(err)?;
    drop(pair.slave);

    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader().map_err(err)?;
    let writer = pair.master.take_writer().map_err(err)?;
    let log: Log = Arc::default();
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.map.lock().unwrap().insert(
        id,
        Session {
            writer,
            master: pair.master,
            killer,
            log: log.clone(),
        },
    );

    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            if let Some(f) = log.lock().unwrap().as_mut() {
                let _ = f.write_all(&buf[..n]);
            }
            if out
                .send(InvokeResponseBody::Raw(buf[..n].to_vec()))
                .is_err()
            {
                break; // window gone
            }
        }
    });
    // ConPTY readers don't hit EOF on child exit, so the exit is detected here and the PTY dropped.
    std::thread::spawn(move || {
        let code = child.wait().map_or(1, |s| s.exit_code());
        app.state::<Sessions>().map.lock().unwrap().remove(&id);
        let _ = app.emit("pty-exit", Exit { id, code });
    });
    Ok(id)
}

#[tauri::command]
pub fn open_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    alias: String,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    let (ssh, alias) = sshconfig::ssh_cmd(&alias);
    let mut cmd = CommandBuilder::new(ssh[0]);
    cmd.args(&ssh[1..]);
    cmd.args(["--", alias]); // `--` so an alias can never be read as an ssh option
    spawn(app, &state, cmd, cols, rows, on_data)
}

/// The user's own shell, for local work next to remote tabs.
#[tauri::command]
pub fn open_local(
    app: AppHandle,
    state: State<'_, Sessions>,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    let mut cmd = if cfg!(windows) {
        let mut c = CommandBuilder::new("powershell.exe");
        c.arg("-NoLogo");
        c
    } else {
        let mut c =
            CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into()));
        c.arg("-l");
        c
    };
    cmd.cwd(sshconfig::home());
    spawn(app, &state, cmd, cols, rows, on_data)
}

fn safe_key_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    ok.then_some(())
        .ok_or_else(|| "Key name may only use letters, digits, . _ -".into())
}

/// Runs ssh-keygen interactively so the passphrase is typed into the terminal, never passed as an argument.
#[tauri::command]
pub fn keygen_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    name: String,
    comment: String,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    safe_key_name(&name)?;
    if comment.chars().any(char::is_control) || comment.len() > 120 {
        return Err("Comment must be a single short line".into());
    }
    let path = sshconfig::ssh_dir().join(&name);
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    std::fs::create_dir_all(sshconfig::ssh_dir()).map_err(err)?;
    let mut cmd = CommandBuilder::new("ssh-keygen");
    cmd.args(["-t", "ed25519", "-C", &comment, "-f"]);
    cmd.arg(&path);
    spawn(app, &state, cmd, cols, rows, on_data)
}

/// Appends a public key to the server's authorized_keys (ssh-copy-id; emulated on Windows).
#[tauri::command]
pub fn copy_id_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    alias: String,
    key: String,
    cols: u16,
    rows: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<u32, String> {
    if !sshconfig::is_safe_alias(&alias) {
        return Err("This alias can't be used here; rename it to letters, digits, . _ -".into());
    }
    safe_key_name(&key)?;
    let public = sshconfig::ssh_dir().join(format!("{key}.pub"));
    if !public.is_file() {
        return Err(format!("{} not found", public.display()));
    }
    let cmd = if cfg!(windows) {
        let lit = public.display().to_string().replace('\'', "''"); // PowerShell single-quote escaping
        let mut c = CommandBuilder::new("powershell.exe");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-Command",
            &format!(
                "Get-Content -Raw -LiteralPath '{lit}' | ssh -- {alias} 'umask 077; mkdir -p ~/.ssh && cat >> ~/.ssh/authorized_keys && echo Key installed.'"
            ),
        ]);
        c
    } else {
        let mut c = CommandBuilder::new("ssh-copy-id");
        c.arg("-i");
        c.arg(&public);
        c.arg(&alias);
        c
    };
    spawn(app, &state, cmd, cols, rows, on_data)
}

#[tauri::command]
pub fn write_session(state: State<'_, Sessions>, id: u32, data: String) -> Result<(), String> {
    let mut map = state.map.lock().unwrap();
    let s = map.get_mut(&id).ok_or("session closed")?;
    s.writer
        .write_all(data.as_bytes())
        .and_then(|_| s.writer.flush())
        .map_err(err)
}

#[tauri::command]
pub fn resize_session(
    state: State<'_, Sessions>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    match state.map.lock().unwrap().get(&id) {
        Some(s) => s.master.resize(size(cols, rows)).map_err(err),
        None => Ok(()),
    }
}

#[tauri::command]
pub fn close_session(state: State<'_, Sessions>, id: u32) {
    if let Some(mut s) = state.map.lock().unwrap().remove(&id) {
        let _ = s.killer.kill();
    }
}

pub fn logs_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .document_dir()
        .map_err(err)?
        .join("Hostdeck")
        .join("logs"))
}

/// UTC timestamp `YYYYMMDD-HHMMSS` without pulling in a date crate.
fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Start writing this session's raw output to `Documents/Hostdeck/logs/<label>-<time>.log`.
#[tauri::command]
pub fn start_log(
    app: AppHandle,
    state: State<'_, Sessions>,
    id: u32,
    label: String,
) -> Result<String, String> {
    let label: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let dir = logs_dir(&app)?;
    std::fs::create_dir_all(&dir).map_err(err)?;
    let path = dir.join(format!("{label}-{}.log", stamp()));
    let file = File::create(&path).map_err(err)?;
    let map = state.map.lock().unwrap();
    let s = map.get(&id).ok_or("session closed")?;
    *s.log.lock().unwrap() = Some(file);
    Ok(path.display().to_string())
}

#[tauri::command]
pub fn stop_log(state: State<'_, Sessions>, id: u32) {
    if let Some(s) = state.map.lock().unwrap().get(&id) {
        s.log.lock().unwrap().take();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamp_shape() {
        let s = super::stamp();
        assert_eq!(s.len(), 15);
        assert!(s.starts_with("20") && s.as_bytes()[8] == b'-');
    }

    #[test]
    fn key_names() {
        assert!(super::safe_key_name("id_ed25519_work").is_ok());
        for bad in ["", "-x", "../x", "a b", ".hidden"] {
            assert!(super::safe_key_name(bad).is_err(), "{bad}");
        }
    }
}
