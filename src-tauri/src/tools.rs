//! SSH housekeeping: keys, known_hosts, PuTTY import, and background port-forward tunnels.
use crate::sshconfig::{self, Host};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager, State};

/// Console tools started from a GUI app would flash a window on Windows.
fn quiet(mut cmd: Command) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.stdin(Stdio::null());
    cmd
}

/// Hosts from every installed WSL distro's ~/.ssh/config. Empty off Windows or without WSL.
pub fn list_wsl_hosts() -> Vec<Host> {
    let wsl = |args: &[&str]| {
        quiet(Command::new("wsl.exe"))
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    };
    if !cfg!(windows) {
        return vec![];
    }
    let Some(raw) = wsl(&["-l", "-q"]) else {
        return vec![];
    };
    // `wsl -l` prints UTF-16LE (UTF-8 when WSL_UTF8=1 is set)
    let names = if raw.len() > 1 && raw[1] == 0 {
        let wide: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&wide)
    } else {
        String::from_utf8_lossy(&raw).into_owned()
    };
    names
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0'))
        .filter(|d| sshconfig::is_safe_alias(d) && !d.starts_with("docker-desktop"))
        .flat_map(|d| {
            let text = wsl(&["-d", d, "-e", "sh", "-c", "cat ~/.ssh/config"]).unwrap_or_default();
            sshconfig::wsl_hosts(d, &String::from_utf8_lossy(&text))
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    name: String,
    kind: String,
    bits: String,
    fingerprint: String,
    comment: String,
    has_private: bool,
}

/// `ssh-keygen -lf` prints: `256 SHA256:abc… comment words (ED25519)`.
fn parse_fingerprint(line: &str) -> Option<(String, String, String, String)> {
    let line = line.trim();
    let (bits, rest) = line.split_once(' ')?;
    let (fp, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let (comment, kind) = match rest.rfind(" (") {
        Some(i) => (&rest[..i], rest[i + 2..].trim_end_matches(')')),
        None => (rest.trim_start_matches('(').trim_end_matches(')'), ""),
    };
    let (comment, kind) = if kind.is_empty() {
        ("", comment)
    } else {
        (comment, kind)
    };
    Some((bits.into(), fp.into(), comment.into(), kind.into()))
}

#[tauri::command]
pub fn list_keys() -> Result<Vec<Key>, String> {
    let dir = sshconfig::ssh_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(vec![]);
    };
    let mut keys = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("pub") {
            continue;
        }
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let out = quiet(Command::new("ssh-keygen"))
            .arg("-lf")
            .arg(&path)
            .output();
        let (bits, fingerprint, comment, kind) = out
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_fingerprint(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        keys.push(Key {
            has_private: dir.join(&name).is_file(),
            name,
            kind,
            bits,
            fingerprint,
            comment,
        });
    }
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(keys)
}

#[tauri::command]
pub fn read_public_key(name: String) -> Result<String, String> {
    let ok = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !ok {
        return Err("bad key name".into());
    }
    std::fs::read_to_string(sshconfig::ssh_dir().join(format!("{name}.pub")))
        .map(|s| s.trim().to_string())
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHost {
    hosts: String,
    key_type: String,
    hashed: bool,
}

#[tauri::command]
pub fn list_known_hosts() -> Vec<KnownHost> {
    let text =
        std::fs::read_to_string(sshconfig::ssh_dir().join("known_hosts")).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let mut hosts = parts.next()?;
            if hosts.starts_with('@') {
                hosts = parts.next()?; // @cert-authority / @revoked marker
            }
            Some(KnownHost {
                hashed: hosts.starts_with("|1|"),
                hosts: hosts.to_string(),
                key_type: parts.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

/// Remove every key for `host` from known_hosts (handles hashed entries); keeps known_hosts.old.
#[tauri::command]
pub fn remove_known_host(host: String) -> Result<String, String> {
    let ok = !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c));
    if !ok {
        return Err("Enter a hostname, IP, or [host]:port".into());
    }
    let out = quiet(Command::new("ssh-keygen"))
        .arg("-R")
        .arg(&host)
        .output()
        .map_err(|e| e.to_string())?;
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        Ok(text.trim().to_string())
    } else {
        Err(text.trim().to_string())
    }
}

/// (session name, settings)
type PuttySession = (String, HashMap<String, String>);

/// PuTTY's saved sessions, returned as host drafts for the UI to review and save.
#[tauri::command]
pub fn import_putty() -> Result<Vec<Host>, String> {
    let sessions = putty_sessions()?;
    Ok(sessions
        .into_iter()
        .filter(|(_, v)| v.get("HostName").is_some_and(|h| !h.is_empty()))
        .filter(|(_, v)| v.get("Protocol").is_none_or(|p| p == "ssh"))
        .map(|(name, v)| {
            let alias: String = percent_decode(&name)
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || "._-".contains(c) {
                        c
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
                .trim_matches('-')
                .to_string();
            let (user, host_name) = match v["HostName"].split_once('@') {
                Some((u, h)) => (u.to_string(), h.to_string()),
                None => (
                    v.get("UserName").cloned().unwrap_or_default(),
                    v["HostName"].clone(),
                ),
            };
            Host {
                alias,
                host_name,
                user,
                port: v
                    .get("PortNumber")
                    .filter(|p| *p != "22")
                    .cloned()
                    .unwrap_or_default(),
                ..Default::default()
            }
        })
        .filter(|h| !h.alias.is_empty())
        .collect())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(windows)]
fn putty_sessions() -> Result<Vec<PuttySession>, String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let Ok(root) =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\SimonTatham\PuTTY\Sessions")
    else {
        return Ok(vec![]);
    };
    let mut out = vec![];
    for name in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey(&name) else {
            continue;
        };
        let mut v = HashMap::new();
        for field in ["HostName", "UserName", "Protocol"] {
            if let Ok(s) = k.get_value::<String, _>(field) {
                v.insert(field.to_string(), s);
            }
        }
        if let Ok(p) = k.get_value::<u32, _>("PortNumber") {
            v.insert("PortNumber".into(), p.to_string());
        }
        out.push((name, v));
    }
    Ok(out)
}

#[cfg(not(windows))]
fn putty_sessions() -> Result<Vec<PuttySession>, String> {
    let dir = sshconfig::home().join(".putty").join("sessions");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(vec![]);
    };
    Ok(entries
        .flatten()
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let v = text
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            (e.file_name().to_string_lossy().into_owned(), v)
        })
        .collect())
}

// ---------- tunnels ----------

#[derive(Default)]
pub struct Tunnels {
    map: Mutex<HashMap<u32, Arc<Mutex<Child>>>>,
    next: AtomicU32,
}

#[derive(Serialize, Clone)]
struct TunnelExit {
    id: u32,
    code: i32,
    error: String,
}

/// Background `ssh -N` with one forward. BatchMode: it can't prompt, so it needs key/agent auth.
#[tauri::command]
pub fn start_tunnel(
    app: AppHandle,
    state: State<'_, Tunnels>,
    alias: String,
    kind: String,
    spec: String,
) -> Result<u32, String> {
    let flag = match kind.as_str() {
        "local" => "-L",
        "remote" => "-R",
        _ => return Err("kind must be local or remote".into()),
    };
    let spec = spec.split_whitespace().collect::<Vec<_>>().join(" ");
    if !sshconfig::valid_forward(&spec) {
        return Err("Use: [bind:]port host:port".into());
    }
    // ssh -L wants `port:host:port`
    let arg = spec.replacen(' ', ":", 1);
    let (ssh, alias) = sshconfig::ssh_cmd(&alias);
    let mut cmd = quiet(Command::new(ssh[0]));
    cmd.args(&ssh[1..])
        .args([
            "-N",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ServerAliveInterval=30",
            flag,
            &arg,
            "--",
            alias,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start ssh: {e}"))?;
    let mut stderr = child.stderr.take().unwrap();
    let child = Arc::new(Mutex::new(child));
    let id = state.next.fetch_add(1, Ordering::Relaxed);
    state.map.lock().unwrap().insert(id, child.clone());

    std::thread::spawn(move || {
        let mut err = String::new();
        let _ = stderr.read_to_string(&mut err); // returns once ssh exits
        let code = child
            .lock()
            .unwrap()
            .wait()
            .map_or(-1, |s| s.code().unwrap_or(-1));
        app.state::<Tunnels>().map.lock().unwrap().remove(&id);
        let error = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .to_string();
        let _ = app.emit("tunnel-exit", TunnelExit { id, code, error });
    });
    Ok(id)
}

#[tauri::command]
pub fn stop_tunnel(state: State<'_, Tunnels>, id: u32) {
    if let Some(c) = state.map.lock().unwrap().remove(&id) {
        let _ = c.lock().unwrap().kill();
    }
}

impl Tunnels {
    pub fn stop_all(&self) {
        for (_, c) in self.map.lock().unwrap().drain() {
            let _ = c.lock().unwrap().kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_line() {
        let (bits, fp, comment, kind) =
            parse_fingerprint("256 SHA256:AbC+def/123 me@laptop work (ED25519)\n").unwrap();
        assert_eq!(
            (bits.as_str(), fp.as_str(), comment.as_str(), kind.as_str()),
            ("256", "SHA256:AbC+def/123", "me@laptop work", "ED25519")
        );
        let (_, _, comment, kind) = parse_fingerprint("3072 SHA256:x (RSA)").unwrap();
        assert_eq!((comment.as_str(), kind.as_str()), ("", "RSA"));
    }

    #[test]
    fn decode() {
        assert_eq!(percent_decode("My%20Server%2Fprod"), "My Server/prod");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
