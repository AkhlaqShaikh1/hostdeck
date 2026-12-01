//! SFTP file browser backend. The SFTP protocol runs over the system `ssh -s <alias> sftp`
//! subsystem (exactly what OpenSSH's `sftp` does), so ~/.ssh/config, keys, agent, known_hosts
//! and ProxyJump all apply. BatchMode means it cannot prompt: key or agent login is required.
use russh_sftp::client::SftpSession;
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::Mutex,
};

struct Conn {
    sftp: Arc<SftpSession>,
    child: Child,
}

#[derive(Default)]
pub struct Sftps {
    map: Mutex<HashMap<u32, Conn>>,
    next: AtomicU32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    name: String,
    size: u64,
    mtime: u64,
    dir: bool,
    link: bool,
    mode: u32,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn session(state: &Sftps, id: u32) -> Result<Arc<SftpSession>, String> {
    state
        .map
        .lock()
        .await
        .get(&id)
        .map(|c| c.sftp.clone())
        .ok_or_else(|| "SFTP session closed".into())
}

/// Connect and return (session id, remote home directory).
#[tauri::command]
pub async fn sftp_open(state: State<'_, Sftps>, alias: String) -> Result<(u32, String), String> {
    let (sftp, child) = connect(&alias).await?;
    let home = sftp.canonicalize(".").await.map_err(err)?.to_string();
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.map.lock().await.insert(
        id,
        Conn {
            sftp: Arc::new(sftp),
            child,
        },
    );
    Ok((id, home))
}

/// Start `ssh -s <alias> sftp` and run the SFTP handshake over its stdio.
/// The returned child must be kept alive (it is killed on drop).
pub async fn connect(alias: &str) -> Result<(SftpSession, Child), String> {
    let (ssh, alias) = crate::sshconfig::ssh_cmd(alias);
    let mut cmd = Command::new(ssh[0]);
    cmd.args(&ssh[1..])
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ServerAliveInterval=30",
            "-s",
            "--",
            alias,
            "sftp",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start ssh: {e}"))?;
    let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let mut stderr = child.stderr.take().unwrap();

    let sftp = match tokio::time::timeout(Duration::from_secs(25), SftpSession::new(stream)).await {
        Ok(Ok(s)) => s,
        failed => {
            let _ = child.start_kill();
            let mut msg = String::new();
            let _ =
                tokio::time::timeout(Duration::from_secs(2), stderr.read_to_string(&mut msg)).await;
            let last = msg
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .to_string();
            let why = match failed {
                Ok(Err(e)) if last.is_empty() => e.to_string(),
                Err(_) if last.is_empty() => "timed out".into(),
                _ => last,
            };
            return Err(
                if why.contains("Permission denied") || why.contains("Host key verification failed")
                {
                    format!("{why}. File browsing needs key or agent login and a known host key: connect once in a terminal tab, or install your key (Keys view).")
                } else {
                    why
                },
            );
        }
    };
    // stderr must keep draining or ssh can block on a full pipe
    tokio::spawn(async move {
        let mut sink = Vec::new();
        let _ = stderr.read_to_end(&mut sink).await;
    });
    Ok((sftp, child))
}

#[tauri::command]
pub async fn sftp_close(state: State<'_, Sftps>, id: u32) -> Result<(), String> {
    if let Some(mut c) = state.map.lock().await.remove(&id) {
        let _ = c.sftp.close().await;
        let _ = c.child.start_kill();
    }
    Ok(())
}

#[tauri::command]
pub async fn sftp_list(
    state: State<'_, Sftps>,
    id: u32,
    path: String,
) -> Result<Vec<Entry>, String> {
    list(&*session(&state, id).await?, path).await
}

pub async fn list(s: &SftpSession, path: String) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = s
        .read_dir(path)
        .await
        .map_err(err)?
        .map(|e| {
            let m = e.metadata();
            let ft = e.file_type();
            Entry {
                name: e.file_name().to_string(),
                size: m.size.unwrap_or(0),
                mtime: m.mtime.unwrap_or(0).into(),
                dir: ft.is_dir(),
                link: ft.is_symlink(),
                mode: m.permissions.unwrap_or(0) & 0o7777,
            }
        })
        .filter(|e| e.name != "." && e.name != "..")
        .collect();
    sort(&mut out);
    Ok(out)
}

fn sort(v: &mut [Entry]) {
    v.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Resolve a path (e.g. a symlinked directory) to its canonical form.
#[tauri::command]
pub async fn sftp_realpath(
    state: State<'_, Sftps>,
    id: u32,
    path: String,
) -> Result<String, String> {
    Ok(session(&state, id)
        .await?
        .canonicalize(path)
        .await
        .map_err(err)?
        .to_string())
}

#[tauri::command]
pub async fn sftp_mkdir(state: State<'_, Sftps>, id: u32, path: String) -> Result<(), String> {
    session(&state, id)
        .await?
        .create_dir(path)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn sftp_rename(
    state: State<'_, Sftps>,
    id: u32,
    from: String,
    to: String,
) -> Result<(), String> {
    session(&state, id)
        .await?
        .rename(from, to)
        .await
        .map_err(err)
}

/// Deletes a file, or an empty directory.
#[tauri::command]
pub async fn sftp_remove(
    state: State<'_, Sftps>,
    id: u32,
    path: String,
    dir: bool,
) -> Result<(), String> {
    let s = session(&state, id).await?;
    if dir {
        s.remove_dir(path).await
    } else {
        s.remove_file(path).await
    }
    .map_err(err)
}

#[derive(Serialize, Clone)]
struct Progress {
    transfer: String,
    done: u64,
    total: u64,
}

const CHUNK: usize = 256 * 1024;

async fn pump<R, W>(
    total: u64,
    mut r: R,
    mut w: W,
    mut progress: impl FnMut(u64, u64),
) -> Result<u64, String>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; CHUNK];
    let (mut done, mut last) = (0u64, Instant::now());
    loop {
        let n = r.read(&mut buf).await.map_err(err)?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n]).await.map_err(err)?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(120) {
            last = Instant::now();
            progress(done, total);
        }
    }
    w.flush().await.map_err(err)?;
    w.shutdown().await.map_err(err)?;
    progress(done, total.max(done));
    Ok(done)
}

fn emitter(app: AppHandle, transfer: String) -> impl FnMut(u64, u64) {
    move |done, total| {
        let _ = app.emit(
            "sftp-progress",
            Progress {
                transfer: transfer.clone(),
                done,
                total,
            },
        );
    }
}

pub async fn download(
    s: &SftpSession,
    remote: String,
    local: &str,
    progress: impl FnMut(u64, u64),
) -> Result<u64, String> {
    let total = s
        .metadata(remote.clone())
        .await
        .map_err(err)?
        .size
        .unwrap_or(0);
    let src = s.open(remote).await.map_err(err)?;
    let dst = tokio::fs::File::create(local).await.map_err(err)?;
    let res = pump(total, src, dst, progress).await;
    if res.is_err() {
        let _ = tokio::fs::remove_file(local).await; // don't leave a truncated file behind
    }
    res
}

pub async fn upload(
    s: &SftpSession,
    local: &str,
    remote: String,
    progress: impl FnMut(u64, u64),
) -> Result<u64, String> {
    let src = tokio::fs::File::open(local).await.map_err(err)?;
    let total = src.metadata().await.map_err(err)?.len();
    let dst = s.create(remote).await.map_err(err)?;
    pump(total, src, dst, progress).await
}

#[tauri::command]
pub async fn sftp_download(
    app: AppHandle,
    state: State<'_, Sftps>,
    id: u32,
    remote: String,
    local: String,
    transfer: String,
) -> Result<u64, String> {
    let s = session(&state, id).await?;
    download(&s, remote, &local, emitter(app, transfer)).await
}

#[tauri::command]
pub async fn sftp_upload(
    app: AppHandle,
    state: State<'_, Sftps>,
    id: u32,
    local: String,
    remote: String,
    transfer: String,
) -> Result<u64, String> {
    let s = session(&state, id).await?;
    upload(&s, &local, remote, emitter(app, transfer)).await
}

// ---------- local side of the two-pane browser ----------

#[tauri::command]
pub fn local_home() -> String {
    crate::sshconfig::home().display().to_string()
}

#[tauri::command]
pub fn local_list(path: String) -> Result<Vec<Entry>, String> {
    let mut out = vec![];
    for e in std::fs::read_dir(&path).map_err(err)?.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        let link = e.file_type().is_ok_and(|t| t.is_symlink());
        out.push(Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            size: meta.len(),
            mtime: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs()),
            dir: meta.is_dir(),
            link,
            mode: 0,
        });
    }
    sort(&mut out);
    Ok(out)
}

/// Parent of a local path, or None at a filesystem root.
#[tauri::command]
pub fn local_parent(path: String) -> Option<String> {
    Path::new(&path).parent().map(|p| p.display().to_string())
}

#[tauri::command]
pub fn local_join(dir: String, name: String) -> Result<String, String> {
    // Names come from the remote server. On Windows `C:x` is drive-relative and `a:b` is an
    // alternate data stream, so ':' is refused along with separators and dot-names.
    let single = matches!(
        Path::new(&name).components().collect::<Vec<_>>().as_slice(),
        [std::path::Component::Normal(_)]
    );
    if !single
        || name.contains(['/', '\\', ':', '\0'])
        || name.trim_end_matches(['.', ' ']).is_empty()
    {
        return Err(format!("unsafe file name from server: {name:?}"));
    }
    let base = PathBuf::from(&dir);
    let joined = base.join(&name);
    if joined.parent() != Some(base.as_path()) {
        return Err(format!("unsafe file name from server: {name:?}"));
    }
    Ok(joined.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_sort_first_case_insensitive() {
        let e = |name: &str, dir| Entry {
            name: name.into(),
            size: 0,
            mtime: 0,
            dir,
            link: false,
            mode: 0,
        };
        let mut v = vec![
            e("b.txt", false),
            e("Zeta", true),
            e("a.txt", false),
            e("alpha", true),
        ];
        sort(&mut v);
        let names: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Zeta", "a.txt", "b.txt"]);
    }

    /// Full protocol path against OpenSSH's sftp-server over pipes (skipped if not installed).
    #[tokio::test]
    async fn sftp_roundtrip_against_sftp_server() {
        let candidates = [
            "C:/Program Files/Git/usr/lib/ssh/sftp-server.exe",
            "/usr/lib/openssh/sftp-server",
            "/usr/lib/ssh/sftp-server",
            "/usr/libexec/sftp-server",
            "/usr/libexec/openssh/sftp-server",
        ];
        let Some(bin) = candidates.iter().find(|p| Path::new(p).exists()) else {
            eprintln!("sftp-server not found; skipping");
            return;
        };
        let dir = std::env::temp_dir().join(format!("hostdeck-sftp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(bin)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let s = SftpSession::new(stream).await.unwrap();

        let src = dir.join("src.bin");
        let data: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&src, &data).unwrap();
        let mut calls = 0;
        let n = upload(&s, src.to_str().unwrap(), "up.bin".into(), |_, _| {
            calls += 1
        })
        .await
        .unwrap();
        assert_eq!(n, data.len() as u64);
        assert!(calls >= 1);

        s.create_dir("sub").await.unwrap();
        let names: Vec<_> = list(&s, ".".into())
            .await
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.dir))
            .collect();
        assert_eq!(names[0], ("sub".to_string(), true));
        assert!(names.contains(&("up.bin".to_string(), false)));

        s.rename("up.bin", "sub/moved.bin").await.unwrap();
        let back = dir.join("back.bin");
        download(
            &s,
            "sub/moved.bin".into(),
            back.to_str().unwrap(),
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&back).unwrap(), data);
        let missing = dir.join("never.bin");
        assert!(
            download(&s, "missing".into(), missing.to_str().unwrap(), |_, _| {})
                .await
                .is_err()
        );
        assert!(!missing.exists(), "failed download must not leave a file");

        s.remove_file("sub/moved.bin").await.unwrap();
        s.remove_dir("sub").await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_join_rejects_traversal() {
        assert!(local_join("/tmp".into(), "../x".into()).is_err());
        assert!(local_join("/tmp".into(), "..".into()).is_err());
        assert!(local_join("/tmp".into(), "ok.txt".into()).is_ok());
        for bad in [
            "C:evil.bat",
            "D:",
            "file.txt:stream",
            ".",
            "...",
            "a/b",
            "a\\b",
            "",
            "nul\0",
        ] {
            assert!(local_join("/tmp".into(), bad.into()).is_err(), "{bad:?}");
        }
    }
}
