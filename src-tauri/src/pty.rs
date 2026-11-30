//! SSH sessions: system `ssh` running in a PTY, output streamed to the UI as events.
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{Read, Write},
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, State};

struct Session {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

#[derive(Default)]
pub struct Sessions {
    map: Mutex<HashMap<u32, Session>>,
    next: AtomicU32,
}

#[derive(Serialize, Clone)]
struct Data {
    id: u32,
    data: Vec<u8>,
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

#[tauri::command]
pub fn open_session(
    app: AppHandle,
    state: State<'_, Sessions>,
    alias: String,
    cols: u16,
    rows: u16,
) -> Result<u32, String> {
    let pair = native_pty_system().openpty(size(cols, rows)).map_err(err)?;
    let mut cmd = CommandBuilder::new("ssh");
    cmd.args(["--", &alias]); // `--` so an alias can never be read as an ssh option
    cmd.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(cmd).map_err(err)?;
    drop(pair.slave);

    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader().map_err(err)?;
    let writer = pair.master.take_writer().map_err(err)?;
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.map.lock().unwrap().insert(
        id,
        Session {
            writer,
            master: pair.master,
            killer,
        },
    );

    let out = app.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            let _ = out.emit(
                "pty-data",
                Data {
                    id,
                    data: buf[..n].to_vec(),
                },
            );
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
