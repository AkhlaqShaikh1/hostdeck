//! `hostdeck mcp`: a Model Context Protocol server over stdio, so AI agents (Claude Code and
//! other MCP clients) can use your hosts.
//!
//! Safety model:
//! - off unless "Allow AI agents" is on in the Agents view;
//! - per-host access: off / read (list, read, download) / full (also run commands, write, upload);
//! - permissions are re-read from hostdeck.json on every call, so changes apply immediately;
//! - ssh runs with BatchMode, so an agent can never answer a password prompt;
//! - `run_interactive` (opt-in) only queues a request: the user approves it in the GUI, which runs
//!   it in a visible terminal where the user types any password; the agent gets the output only;
//! - every call is recorded in the agent_log table of hostdeck.db (commands and paths, never file contents).
use crate::{db, sftp, sshconfig, state};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, Write},
    path::{Component, Path, PathBuf},
    process::Stdio,
    time::Duration,
};

const OUTPUT_CAP: usize = 64 * 1024;
const READ_DEFAULT: u64 = 256 * 1024;
const READ_MAX: u64 = 2 * 1024 * 1024;
/// How long a queued interactive request may wait; older ones are ignored by the GUI.
pub const REQUEST_MAX_AGE_MS: i64 = 15 * 60 * 1000;
const COMMAND_MAX: usize = 4000;

#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Access {
    Off,
    Read,
    Full,
}

struct Policy {
    enabled: bool,
    /// Agents may queue commands for the user to approve and run in a visible terminal.
    interactive: bool,
    hosts: HashMap<String, Access>,
    /// The only local folder agent file transfers may read from or write to.
    folder: PathBuf,
}

/// Default local folder for agent file transfers.
pub fn default_agent_folder() -> PathBuf {
    sshconfig::home()
        .join("Documents")
        .join("Hostdeck")
        .join("agent-files")
}

/// Resolve `p` (relative to `base`, or absolute) and refuse anything outside `base`.
/// Symlinks and `..` are resolved before the check, so neither can escape.
fn confine(base: &Path, p: &str, must_exist: bool) -> Result<PathBuf, String> {
    let outside = || {
        format!(
            "Local paths must be inside the agent folder {}",
            base.display()
        )
    };
    std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let root = base.canonicalize().map_err(|e| e.to_string())?;
    let given = Path::new(p);
    if given
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(outside());
    }
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    let resolved = if must_exist {
        joined.canonicalize().map_err(|e| format!("{p}: {e}"))?
    } else {
        let name = joined.file_name().ok_or_else(outside)?.to_owned();
        let parent = joined.parent().ok_or_else(outside)?;
        if !given.is_absolute() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        parent.canonicalize().map_err(|_| outside())?.join(name)
    };
    if resolved.starts_with(&root) && resolved != root {
        Ok(resolved)
    } else {
        Err(outside())
    }
}

impl Policy {
    fn from_state(s: &Value) -> Policy {
        let a = &s["agents"];
        let hosts = a["hosts"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| {
                        let access = match v.as_str() {
                            Some("full") => Access::Full,
                            Some("read") => Access::Read,
                            _ => Access::Off,
                        };
                        (k.clone(), access)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Policy {
            enabled: a["enabled"].as_bool() == Some(true),
            interactive: a["interactive"].as_bool() == Some(true),
            hosts,
            folder: a["folder"]
                .as_str()
                .filter(|f| !f.trim().is_empty())
                .map_or_else(default_agent_folder, PathBuf::from),
        }
    }

    fn load() -> Policy {
        Policy::from_state(&state::read().unwrap_or(Value::Null))
    }

    fn require(&self, host: &str, need: Access) -> Result<(), String> {
        if !self.enabled {
            return Err(
                "AI agent access is turned off. The user can enable it in Hostdeck → Agents."
                    .into(),
            );
        }
        let have = self.hosts.get(host).copied().unwrap_or(Access::Off);
        if have >= need {
            Ok(())
        } else if have == Access::Off {
            Err(format!("Host '{host}' is not shared with agents. The user can share it in Hostdeck → Agents."))
        } else {
            Err(format!("Host '{host}' is shared read-only. Running commands or writing needs 'Full' access, which only the user can grant in Hostdeck → Agents."))
        }
    }

    fn require_interactive(&self, host: &str) -> Result<(), String> {
        self.require(host, Access::Full)?;
        if self.interactive {
            Ok(())
        } else {
            Err("Interactive commands are turned off. The user can allow them in Hostdeck → Agents.".into())
        }
    }
}

/// Policy check for the GUI before it starts an approved interactive request.
pub fn interactive_allowed(host: &str) -> Result<(), String> {
    Policy::load().require_interactive(host)
}

fn tools() -> Value {
    let host = json!({ "type": "string", "description": "Host alias from list_hosts" });
    json!([
        {
            "name": "list_hosts",
            "description": "List the SSH hosts the user has shared with agents, with each host's access level (read or full). Call this first.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "run_command",
            "description": "Run a shell command on a host over SSH and return exit code, stdout and stderr. Needs 'full' access. Non-interactive: no TTY, no password prompts. Output is capped at 64 KB per stream.",
            "inputSchema": { "type": "object", "required": ["host", "command"], "properties": {
                "host": host,
                "command": { "type": "string", "description": "Command line, run by the remote user's shell" },
                "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 600, "description": "Default 60" }
            } }
        },
        {
            "name": "run_interactive",
            "description": "Run a command that needs a terminal or the user's input, such as sudo with a password prompt. The user sees the command in Hostdeck, approves or denies it, and types any password themselves in a visible terminal; you never see what they type. Returns exit code and the terminal output (last 64 KB). Waits up to timeout_secs for approval and completion. Needs 'full' access and the user's opt-in. Use run_command for anything that does not need input.",
            "inputSchema": { "type": "object", "required": ["host", "command"], "properties": {
                "host": host,
                "command": { "type": "string", "description": "Command line, run by the remote user's shell with a TTY" },
                "timeout_secs": { "type": "integer", "minimum": 10, "maximum": 900, "description": "Default 300" }
            } }
        },
        {
            "name": "list_directory",
            "description": "List a remote directory over SFTP (name, size, modified time, type). Needs 'read' access.",
            "inputSchema": { "type": "object", "required": ["host", "path"], "properties": {
                "host": host, "path": { "type": "string", "description": "Remote path; '.' is the home directory" }
            } }
        },
        {
            "name": "read_file",
            "description": "Read a remote text file over SFTP. Needs 'read' access. Returns at most max_bytes (default 256 KB, max 2 MB).",
            "inputSchema": { "type": "object", "required": ["host", "path"], "properties": {
                "host": host, "path": { "type": "string" },
                "max_bytes": { "type": "integer", "minimum": 1, "maximum": READ_MAX }
            } }
        },
        {
            "name": "write_file",
            "description": "Create or overwrite a remote file over SFTP with the given text. Needs 'full' access.",
            "inputSchema": { "type": "object", "required": ["host", "path", "content"], "properties": {
                "host": host, "path": { "type": "string" }, "content": { "type": "string" }
            } }
        },
        {
            "name": "download_file",
            "description": "Copy a remote file into the user's agent folder on this computer over SFTP. local_path is relative to that folder (absolute paths must point inside it). Needs 'read' access.",
            "inputSchema": { "type": "object", "required": ["host", "remote_path", "local_path"], "properties": {
                "host": host, "remote_path": { "type": "string" }, "local_path": { "type": "string" }
            } }
        },
        {
            "name": "upload_file",
            "description": "Copy a file from the user's agent folder on this computer to the host over SFTP. local_path is relative to that folder (absolute paths must point inside it). Needs 'full' access.",
            "inputSchema": { "type": "object", "required": ["host", "local_path", "remote_path"], "properties": {
                "host": host, "local_path": { "type": "string" }, "remote_path": { "type": "string" }
            } }
        },
        {
            "name": "list_snippets",
            "description": "List the user's saved command snippets (name and command). Useful hints for how the user operates their servers.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

fn arg<'a>(args: &'a Value, k: &str) -> Result<&'a str, String> {
    args[k]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing '{k}'"))
}

fn cap(s: &[u8]) -> String {
    let text = String::from_utf8_lossy(&s[..s.len().min(OUTPUT_CAP)]).into_owned();
    if s.len() > OUTPUT_CAP {
        format!("{text}\n[… truncated, {} bytes total]", s.len())
    } else {
        text
    }
}

async fn run_command(host: &str, command: &str, timeout: u64) -> Result<String, String> {
    let (ssh, host) = sshconfig::ssh_cmd(host);
    let mut cmd = tokio::process::Command::new(ssh[0]);
    cmd.args(&ssh[1..])
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=15",
            "--",
            host,
            command,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let child = cmd
        .spawn()
        .map_err(|e| format!("could not start ssh: {e}"))?;
    let out = tokio::time::timeout(Duration::from_secs(timeout), child.wait_with_output())
        .await
        .map_err(|_| format!("timed out after {timeout}s (process killed)"))?
        .map_err(|e| e.to_string())?;
    let code = out.status.code().map_or("killed".into(), |c| c.to_string());
    let hint = if out.status.code() == Some(255) {
        "\n(exit 255 is usually an ssh connection or login failure: agents need key or agent login, and the host key must already be known)"
    } else {
        ""
    };
    Ok(format!(
        "exit code: {code}{hint}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        cap(&out.stdout),
        cap(&out.stderr)
    ))
}

/// Queue a request for the GUI and wait until the user has run, denied or ignored it.
async fn run_interactive(
    client: &str,
    host: &str,
    command: &str,
    timeout: u64,
) -> Result<String, String> {
    if command.len() > COMMAND_MAX || command.contains(' ') {
        return Err(format!(
            "command must be at most {COMMAND_MAX} bytes with no NUL characters"
        ));
    }
    let dir = state::config_dir();
    let id = db::open(&dir).and_then(|c| db::insert_request(&c, client, host, command))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let conn = db::open(&dir)?;
        let r = db::get_request(&conn, id)?;
        match r["status"].as_str().unwrap_or("") {
            "done" => {
                let code = r["exitCode"]
                    .as_i64()
                    .map_or("unknown".into(), |c| c.to_string());
                return Ok(format!(
                    "exit code: {code}
--- terminal output ---
{}",
                    r["output"].as_str().unwrap_or("")
                ));
            }
            "denied" => return Err("The user denied this command.".into()),
            "expired" => return Err("This request was cancelled.".into()),
            _ => {}
        }
        if tokio::time::Instant::now() >= deadline {
            if db::finish_request(&conn, id, "pending", "expired", None, "")? {
                return Err(format!("No answer within {timeout}s. The Hostdeck app must be open for the user to approve interactive commands."));
            }
            return Err(format!("The user approved the command, but it was still running after {timeout}s. Ask the user for the result."));
        }
    }
}

async fn call(policy: &Policy, client: &str, name: &str, args: &Value) -> Result<String, String> {
    let host = || arg(args, "host");
    match name {
        "list_hosts" => {
            if !policy.enabled {
                return Err(policy.require("", Access::Read).unwrap_err());
            }
            let mut hosts = sshconfig::list(&sshconfig::path()).map_err(|e| e.to_string())?;
            // only start WSL when a WSL host is actually shared
            if policy
                .hosts
                .iter()
                .any(|(k, &a)| k.starts_with("wsl:") && a != Access::Off)
            {
                let wsl = tauri::async_runtime::spawn_blocking(crate::tools::list_wsl_hosts);
                hosts.extend(wsl.await.unwrap_or_default());
            }
            let shared: Vec<Value> = hosts
                .into_iter()
                .filter_map(|h| {
                    let access = *policy.hosts.get(&h.alias)?;
                    (access != Access::Off).then(|| json!({
                        "host": h.alias, "hostName": h.host_name, "user": h.user,
                        "port": if h.port.is_empty() { "22".into() } else { h.port },
                        "group": h.group, "access": if access == Access::Full { "full" } else { "read" },
                    }))
                })
                .collect();
            if shared.is_empty() {
                return Ok("No hosts are shared with agents yet. Ask the user to share hosts in Hostdeck → Agents.".into());
            }
            serde_json::to_string_pretty(&shared).map_err(|e| e.to_string())
        }
        "list_snippets" => {
            if !policy.enabled {
                return Err(policy.require("", Access::Read).unwrap_err());
            }
            let s = state::read()?;
            let list: Vec<Value> = s["snippets"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|x| json!({ "name": x["name"], "command": x["command"] }))
                .collect();
            serde_json::to_string_pretty(&list).map_err(|e| e.to_string())
        }
        "run_command" => {
            let host = host()?;
            policy.require(host, Access::Full)?;
            let timeout = args["timeout_secs"].as_u64().unwrap_or(60).clamp(1, 600);
            run_command(host, arg(args, "command")?, timeout).await
        }
        "run_interactive" => {
            let host = host()?;
            policy.require_interactive(host)?;
            let timeout = args["timeout_secs"].as_u64().unwrap_or(300).clamp(10, 900);
            run_interactive(client, host, arg(args, "command")?, timeout).await
        }
        "list_directory" => {
            let host = host()?;
            policy.require(host, Access::Read)?;
            let (s, _child) = sftp::connect(host).await?;
            let entries = sftp::list(&s, arg(args, "path")?.to_string()).await?;
            serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())
        }
        "read_file" => {
            let host = host()?;
            policy.require(host, Access::Read)?;
            let path = arg(args, "path")?;
            let max = args["max_bytes"]
                .as_u64()
                .unwrap_or(READ_DEFAULT)
                .clamp(1, READ_MAX);
            let (s, _child) = sftp::connect(host).await?;
            let size = s
                .metadata(path)
                .await
                .map_err(|e| e.to_string())?
                .size
                .unwrap_or(0);
            let mut f = s.open(path).await.map_err(|e| e.to_string())?;
            use tokio::io::AsyncReadExt;
            let mut buf = Vec::new();
            (&mut f)
                .take(max)
                .read_to_end(&mut buf)
                .await
                .map_err(|e| e.to_string())?;
            if buf.contains(&0) {
                return Err(format!(
                    "{path} looks binary ({size} bytes). Use download_file instead."
                ));
            }
            let mut text = String::from_utf8_lossy(&buf).into_owned();
            if size > max {
                text.push_str(&format!("\n[… showing first {max} of {size} bytes]"));
            }
            Ok(text)
        }
        "write_file" => {
            let host = host()?;
            policy.require(host, Access::Full)?;
            let content = args["content"].as_str().ok_or("missing 'content'")?;
            let (s, _child) = sftp::connect(host).await?;
            s.write(arg(args, "path")?, content.as_bytes())
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!("wrote {} bytes", content.len()))
        }
        "download_file" => {
            let host = host()?;
            policy.require(host, Access::Read)?;
            let (s, _child) = sftp::connect(host).await?;
            let local = confine(&policy.folder, arg(args, "local_path")?, false)?;
            let n = sftp::download(
                &s,
                arg(args, "remote_path")?.into(),
                &local.to_string_lossy(),
                |_, _| {},
            )
            .await?;
            Ok(format!("downloaded {n} bytes"))
        }
        "upload_file" => {
            let host = host()?;
            policy.require(host, Access::Full)?;
            let (s, _child) = sftp::connect(host).await?;
            let local = confine(&policy.folder, arg(args, "local_path")?, true)?;
            let n = sftp::upload(
                &s,
                &local.to_string_lossy(),
                arg(args, "remote_path")?.into(),
                |_, _| {},
            )
            .await?;
            Ok(format!("uploaded {n} bytes"))
        }
        _ => Err(format!("unknown tool '{name}'")),
    }
}

/// Short, content-free description of a call for the activity log.
fn detail(name: &str, args: &Value) -> String {
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    match name {
        "run_command" | "run_interactive" => s("command"),
        "list_directory" | "read_file" | "write_file" => s("path"),
        "download_file" => format!("{} → {}", s("remote_path"), s("local_path")),
        "upload_file" => format!("{} → {}", s("local_path"), s("remote_path")),
        _ => String::new(),
    }
}

fn log(client: &str, tool: &str, args: &Value, ok: bool, summary: &str) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    // char-based cut: String::truncate panics inside a multi-byte character
    let d: String = detail(tool, args).chars().take(500).collect();
    let entry = json!({
        "ts": ts, "client": client, "tool": tool, "host": args["host"].as_str().unwrap_or(""),
        "detail": d, "ok": ok, "summary": summary.lines().next().unwrap_or("").chars().take(200).collect::<String>(),
    });
    if let Err(err) = db::open(&state::config_dir()).and_then(|c| db::insert_log(&c, &entry)) {
        eprintln!("hostdeck: could not write agent activity log: {err}");
    }
}

fn reply(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Handle one JSON-RPC message; `None` for notifications.
async fn handle(msg: &Value, client: &mut String, policy: impl Fn() -> Policy) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let params = &msg["params"];
    Some(match msg["method"].as_str().unwrap_or("") {
        "initialize" => {
            if let Some(name) = params["clientInfo"]["name"].as_str() {
                *client = name.chars().take(60).collect();
            }
            reply(
                &id,
                json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "hostdeck", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Hostdeck gives access to the SSH hosts the user chose to share. Call list_hosts first. Each host is 'read' (list/read/download files) or 'full' (also run commands, write, upload). Everything you do is logged and shown to the user."
                }),
            )
        }
        "ping" => reply(&id, json!({})),
        "tools/list" => reply(&id, json!({ "tools": tools() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let res = call(&policy(), client, name, &args).await;
            let (ok, text) = match res {
                Ok(t) => (true, t),
                Err(e) => (false, e),
            };
            log(client, name, &args, ok, &text);
            reply(
                &id,
                json!({ "content": [{ "type": "text", "text": text }], "isError": !ok }),
            )
        }
        m => error(&id, -32601, &format!("method not found: {m}")),
    })
}

/// Entry point for `hostdeck mcp`. Newline-delimited JSON-RPC on stdin/stdout.
pub fn run() -> i32 {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut client = String::from("unknown");
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => tauri::async_runtime::block_on(handle(&msg, &mut client, Policy::load)),
            Err(e) => Some(error(&Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(r) = response {
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests that point HOSTDECK_CONFIG_DIR somewhere must not run at the same time.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn policy() -> Policy {
        Policy::from_state(
            &json!({ "agents": { "enabled": true, "hosts": { "web": "full", "db": "read", "old": "off", "wsl:Ubuntu:box": "read" } } }),
        )
    }

    #[test]
    fn access_levels() {
        let p = policy();
        assert!(p.require("web", Access::Full).is_ok());
        assert!(p.require("db", Access::Read).is_ok());
        assert!(p
            .require("db", Access::Full)
            .unwrap_err()
            .contains("read-only"));
        assert!(p
            .require("old", Access::Read)
            .unwrap_err()
            .contains("not shared"));
        assert!(p.require("unknown", Access::Read).is_err());
        // WSL hosts are policed by their full `wsl:<distro>:<alias>` key, never the bare alias
        assert!(p.require("wsl:Ubuntu:box", Access::Read).is_ok());
        assert!(p.require("wsl:Ubuntu:box", Access::Full).is_err());
        assert!(p.require("box", Access::Read).is_err());
        assert!(p.require("wsl:Debian:box", Access::Read).is_err());
        let off = Policy::from_state(
            &json!({ "agents": { "enabled": false, "hosts": { "web": "full" } } }),
        );
        assert!(off
            .require("web", Access::Read)
            .unwrap_err()
            .contains("turned off"));
        assert!(!Policy::from_state(&Value::Null).enabled, "off by default");
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)] // serializes env-var tests; each has its own runtime
    async fn protocol_flow() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        // keep the activity log written by tools/call out of the real config folder
        let dir = std::env::temp_dir().join(format!("hostdeck-mcp-{}", std::process::id()));
        std::env::set_var("HOSTDECK_CONFIG_DIR", &dir);
        let mut client = String::new();
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": "claude-code" } } });
        let r = handle(&init, &mut client, policy).await.unwrap();
        assert_eq!(r["result"]["serverInfo"]["name"], "hostdeck");
        assert_eq!(client, "claude-code");

        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle(&note, &mut client, policy).await.is_none());

        let r = handle(
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            &mut client,
            policy,
        )
        .await
        .unwrap();
        let names: Vec<_> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"run_command") && names.contains(&"read_file"));

        // denied before any ssh process is started
        let call = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "run_command", "arguments": { "host": "db", "command": "rm -rf /" } } });
        let r = handle(&call, &mut client, policy).await.unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("read-only"));

        let r = handle(
            &json!({ "jsonrpc": "2.0", "id": 4, "method": "nope" }),
            &mut client,
            policy,
        )
        .await
        .unwrap();
        assert_eq!(r["error"]["code"], -32601);

        let entry = crate::db::read_log(&crate::db::open(&dir).unwrap(), 1)
            .unwrap()
            .remove(0);
        assert_eq!(
            (
                entry["client"].as_str(),
                entry["tool"].as_str(),
                entry["ok"].as_bool()
            ),
            (Some("claude-code"), Some("run_command"), Some(false))
        );
        assert_eq!(entry["detail"], "rm -rf /");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)] // serializes env-var tests; each has its own runtime
    async fn interactive_requests_need_opt_in_and_user_approval() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("hostdeck-mcp-int-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("HOSTDECK_CONFIG_DIR", &dir);
        let cmd = |c: &str| json!({ "host": "web", "command": c, "timeout_secs": 10 });

        // off unless opted in, and never on read-only hosts; nothing is queued when refused
        let err = call(&policy(), "c", "run_interactive", &cmd("sudo id"))
            .await
            .unwrap_err();
        assert!(err.contains("turned off"), "{err}");
        let on = Policy::from_state(
            &json!({ "agents": { "enabled": true, "interactive": true, "hosts": { "web": "full", "db": "read" } } }),
        );
        let err = call(
            &on,
            "c",
            "run_interactive",
            &json!({ "host": "db", "command": "sudo id" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("read-only"), "{err}");
        let err = call(&on, "c", "run_interactive", &cmd("a b"))
            .await
            .unwrap_err();
        assert!(err.contains("NUL"), "{err}");
        assert!(
            db::pending_requests(&db::open(&dir).unwrap(), REQUEST_MAX_AGE_MS)
                .unwrap()
                .is_empty()
        );

        // the GUI: wait for the request, then answer it
        let answer = |status: &'static str| {
            let dir = dir.clone();
            async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let c = db::open(&dir).unwrap();
                    let Some(r) = db::pending_requests(&c, REQUEST_MAX_AGE_MS).unwrap().pop()
                    else {
                        continue;
                    };
                    assert_eq!(
                        (r["client"].as_str(), r["host"].as_str()),
                        (Some("claude-code"), Some("web"))
                    );
                    let id = r["id"].as_i64().unwrap();
                    if status == "done" {
                        db::claim_request(&c, id, REQUEST_MAX_AGE_MS).unwrap();
                        db::finish_request(
                            &c,
                            id,
                            "running",
                            "done",
                            Some(0),
                            "[sudo] password for me:
uid=0(root)",
                        )
                        .unwrap();
                    } else {
                        db::finish_request(&c, id, "pending", status, None, "").unwrap();
                    }
                    break;
                }
            }
        };
        let args = cmd("sudo id");
        let (res, ()) = tokio::join!(
            call(&on, "claude-code", "run_interactive", &args),
            answer("done")
        );
        let out = res.unwrap();
        assert!(
            out.starts_with("exit code: 0") && out.contains("uid=0(root)"),
            "{out}"
        );
        let args = cmd("sudo rm -rf /");
        let (res, ()) = tokio::join!(
            call(&on, "claude-code", "run_interactive", &args),
            answer("denied")
        );
        assert!(res.unwrap_err().contains("denied"));
        assert_eq!(detail("run_interactive", &cmd("sudo id")), "sudo id");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agent_file_paths_are_confined() {
        let base = std::env::temp_dir().join(format!("hostdeck-confine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = {
            std::fs::create_dir_all(&base).unwrap();
            base.canonicalize().unwrap()
        };
        assert_eq!(
            confine(&base, "out.txt", false).unwrap(),
            root.join("out.txt")
        );
        assert_eq!(
            confine(&base, "sub/dir/out.txt", false).unwrap(),
            root.join("sub").join("dir").join("out.txt")
        );
        assert!(confine(&base, "../escape.txt", false).is_err());
        assert!(confine(&base, "sub/../../escape.txt", false).is_err());
        let outside = std::env::temp_dir().join("hostdeck-outside.txt");
        assert!(
            confine(&base, outside.to_str().unwrap(), false).is_err(),
            "absolute path outside"
        );
        assert!(
            confine(&base, "missing.txt", true).is_err(),
            "upload source must exist"
        );
        std::fs::write(root.join("in.txt"), "x").unwrap();
        assert!(
            confine(&base, root.join("in.txt").to_str().unwrap(), true).is_ok(),
            "absolute path inside"
        );
        assert!(confine(&base, ".", false).is_err() && confine(&base, "", false).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn output_is_capped() {
        let big = vec![b'a'; OUTPUT_CAP + 10];
        assert!(cap(&big).contains("truncated"));
        assert_eq!(cap(b"ok"), "ok");
    }
}
