//! SQLite storage for app data (`hostdeck.db` in the app config folder).
//!
//! Hosts are NOT stored here; they stay in ~/.ssh/config so plain `ssh <alias>` keeps working.
//! The GUI and the `hostdeck mcp` process open the same database, so it runs in WAL mode
//! with a busy timeout. The UI still exchanges one JSON document (`read`/`write`); this module
//! maps it onto tables.
use rusqlite::{params, Connection, Transaction};
use serde_json::{json, Map, Value};
use std::{path::Path, time::Duration};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA_V1: &str = "
CREATE TABLE kv (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL                     -- JSON
) STRICT;
CREATE TABLE snippets (
    id       TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    name     TEXT NOT NULL,
    command  TEXT NOT NULL,
    run      INTEGER NOT NULL DEFAULT 1 CHECK (run IN (0, 1))
) STRICT;
CREATE TABLE tunnels (
    id        TEXT PRIMARY KEY,
    position  INTEGER NOT NULL,
    name      TEXT NOT NULL,
    alias     TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK (kind IN ('local', 'remote')),
    spec      TEXT NOT NULL,
    autostart INTEGER NOT NULL DEFAULT 0 CHECK (autostart IN (0, 1))
) STRICT;
CREATE TABLE favorites (
    alias    TEXT PRIMARY KEY,
    position INTEGER NOT NULL
) STRICT;
CREATE TABLE recents (
    alias     TEXT PRIMARY KEY,
    last_used INTEGER NOT NULL              -- unix ms
) STRICT;
CREATE TABLE agent_hosts (
    alias  TEXT PRIMARY KEY,
    access TEXT NOT NULL CHECK (access IN ('read', 'full'))
) STRICT;
CREATE TABLE agent_log (
    id      INTEGER PRIMARY KEY,
    ts      INTEGER NOT NULL,               -- unix ms
    client  TEXT NOT NULL,
    tool    TEXT NOT NULL,
    host    TEXT NOT NULL,
    detail  TEXT NOT NULL,
    ok      INTEGER NOT NULL CHECK (ok IN (0, 1)),
    summary TEXT NOT NULL
) STRICT;
CREATE INDEX agent_log_ts ON agent_log (ts DESC);
";

/// Keys stored in their own tables; everything else in the document goes to `kv`.
const TABLED: [&str; 5] = ["snippets", "tunnels", "fav", "recent", "agents"];

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

pub fn open(dir: &Path) -> Result<Connection, String> {
    std::fs::create_dir_all(dir).map_err(e)?;
    let mut conn = Connection::open(dir.join("hostdeck.db")).map_err(e)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(e)?;
    conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
        .map_err(e)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;").map_err(e)?;
    migrate(&mut conn, dir)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection, dir: &Path) -> Result<(), String> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(e)?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction().map_err(e)?;
    tx.execute_batch(SCHEMA_V1).map_err(e)?;
    import_legacy(&tx, dir)?;
    tx.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))
        .map_err(e)?;
    tx.commit().map_err(e)?;
    // Keep the old files (renamed) so nothing is lost if the user downgrades.
    for f in ["hostdeck.json", "agent-log.jsonl"] {
        let p = dir.join(f);
        if p.exists() {
            let _ = std::fs::rename(&p, dir.join(format!("{f}.migrated")));
        }
    }
    Ok(())
}

/// One-time import from the JSON files used before SQLite.
fn import_legacy(tx: &Transaction, dir: &Path) -> Result<(), String> {
    if let Ok(text) = std::fs::read_to_string(dir.join("hostdeck.json")) {
        let doc: Value = serde_json::from_str(&text)
            .map_err(|err| format!("hostdeck.json is corrupt: {err}"))?;
        write_tx(tx, &doc)?;
    }
    if let Ok(text) = std::fs::read_to_string(dir.join("agent-log.jsonl")) {
        for entry in text
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        {
            insert_log(tx, &entry)?;
        }
    }
    Ok(())
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn write_tx(tx: &Transaction, doc: &Value) -> Result<(), String> {
    let obj = doc.as_object().ok_or("state must be an object")?;
    tx.execute_batch(
        "DELETE FROM kv; DELETE FROM snippets; DELETE FROM tunnels; DELETE FROM favorites;
         DELETE FROM recents; DELETE FROM agent_hosts;",
    )
    .map_err(e)?;

    for (k, v) in obj.iter().filter(|(k, _)| !TABLED.contains(&k.as_str())) {
        tx.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)",
            params![k, v.to_string()],
        )
        .map_err(e)?;
    }
    for (i, sn) in doc["snippets"].as_array().into_iter().flatten().enumerate() {
        tx.execute(
            "INSERT OR REPLACE INTO snippets (id, position, name, command, run) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![s(&sn["id"]), i as i64, s(&sn["name"]), s(&sn["command"]), sn["run"].as_bool().unwrap_or(true)],
        )
        .map_err(e)?;
    }
    for (i, t) in doc["tunnels"].as_array().into_iter().flatten().enumerate() {
        let kind = if s(&t["kind"]) == "remote" {
            "remote"
        } else {
            "local"
        };
        tx.execute(
            "INSERT OR REPLACE INTO tunnels (id, position, name, alias, kind, spec, autostart) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![s(&t["id"]), i as i64, s(&t["name"]), s(&t["alias"]), kind, s(&t["spec"]), t["autostart"].as_bool().unwrap_or(false)],
        )
        .map_err(e)?;
    }
    for (i, a) in doc["fav"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .enumerate()
    {
        tx.execute(
            "INSERT OR REPLACE INTO favorites (alias, position) VALUES (?1, ?2)",
            params![a, i as i64],
        )
        .map_err(e)?;
    }
    for (a, ts) in doc["recent"].as_object().into_iter().flatten() {
        tx.execute(
            "INSERT OR REPLACE INTO recents (alias, last_used) VALUES (?1, ?2)",
            params![a, ts.as_i64().unwrap_or(0)],
        )
        .map_err(e)?;
    }
    let agents = &doc["agents"];
    for (a, level) in agents["hosts"].as_object().into_iter().flatten() {
        if let Some(level @ ("read" | "full")) = level.as_str() {
            tx.execute(
                "INSERT INTO agent_hosts (alias, access) VALUES (?1, ?2)",
                params![a, level],
            )
            .map_err(e)?;
        }
    }
    let mut agent_kv = Map::new();
    agent_kv.insert(
        "enabled".into(),
        json!(agents["enabled"].as_bool() == Some(true)),
    );
    if let Some(f) = agents["folder"].as_str() {
        agent_kv.insert("folder".into(), json!(f));
    }
    tx.execute(
        "INSERT INTO kv (key, value) VALUES ('agents', ?1)",
        params![Value::Object(agent_kv).to_string()],
    )
    .map_err(e)?;
    Ok(())
}

/// Replace the stored app data with `doc` (one transaction).
pub fn write(conn: &mut Connection, doc: &Value) -> Result<(), String> {
    let tx = conn.transaction().map_err(e)?;
    write_tx(&tx, doc)?;
    tx.commit().map_err(e)
}

/// The app data as the JSON document the UI and MCP server use.
pub fn read(conn: &Connection) -> Result<Value, String> {
    let mut doc = Map::new();
    let mut stmt = conn.prepare("SELECT key, value FROM kv").map_err(e)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(e)?;
    for row in rows {
        let (k, v) = row.map_err(e)?;
        doc.insert(k, serde_json::from_str(&v).unwrap_or(Value::Null));
    }

    let mut stmt = conn
        .prepare("SELECT id, name, command, run FROM snippets ORDER BY position")
        .map_err(e)?;
    let snippets: Vec<Value> = stmt
        .query_map([], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "command": r.get::<_, String>(2)?, "run": r.get::<_, bool>(3)? })))
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    doc.insert("snippets".into(), Value::Array(snippets));

    let mut stmt = conn
        .prepare("SELECT id, name, alias, kind, spec, autostart FROM tunnels ORDER BY position")
        .map_err(e)?;
    let tunnels: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "alias": r.get::<_, String>(2)?,
                       "kind": r.get::<_, String>(3)?, "spec": r.get::<_, String>(4)?, "autostart": r.get::<_, bool>(5)? }))
        })
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    doc.insert("tunnels".into(), Value::Array(tunnels));

    let mut stmt = conn
        .prepare("SELECT alias FROM favorites ORDER BY position")
        .map_err(e)?;
    let fav: Vec<Value> = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(e)?
        .filter_map(Result::ok)
        .map(Value::String)
        .collect();
    doc.insert("fav".into(), Value::Array(fav));

    let mut stmt = conn
        .prepare("SELECT alias, last_used FROM recents")
        .map_err(e)?;
    let recent: Map<String, Value> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(e)?
        .filter_map(Result::ok)
        .map(|(a, t)| (a, json!(t)))
        .collect();
    doc.insert("recent".into(), Value::Object(recent));

    let mut agents = doc
        .remove("agents")
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "enabled": false }));
    let mut stmt = conn
        .prepare("SELECT alias, access FROM agent_hosts")
        .map_err(e)?;
    let hosts: Map<String, Value> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(e)?
        .filter_map(Result::ok)
        .map(|(a, l)| (a, Value::String(l)))
        .collect();
    agents["hosts"] = Value::Object(hosts);
    doc.insert("agents".into(), agents);
    Ok(Value::Object(doc))
}

pub fn insert_log(conn: &Connection, entry: &Value) -> Result<(), String> {
    conn.execute(
        "INSERT INTO agent_log (ts, client, tool, host, detail, ok, summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            entry["ts"].as_i64().unwrap_or(0),
            s(&entry["client"]),
            s(&entry["tool"]),
            s(&entry["host"]),
            s(&entry["detail"]),
            entry["ok"].as_bool().unwrap_or(false),
            s(&entry["summary"]),
        ],
    )
    .map(|_| ())
    .map_err(e)
}

/// Newest-first agent activity.
pub fn read_log(conn: &Connection, limit: usize) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare("SELECT ts, client, tool, host, detail, ok, summary FROM agent_log ORDER BY ts DESC, id DESC LIMIT ?1")
        .map_err(e)?;
    let rows = stmt
        .query_map([limit as i64], |r| {
            Ok(json!({ "ts": r.get::<_, i64>(0)?, "client": r.get::<_, String>(1)?, "tool": r.get::<_, String>(2)?,
                       "host": r.get::<_, String>(3)?, "detail": r.get::<_, String>(4)?, "ok": r.get::<_, bool>(5)?,
                       "summary": r.get::<_, String>(6)? }))
        })
        .map_err(e)?
        .collect::<Result<_, _>>()
        .map_err(e)?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("hostdeck-db-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Value {
        json!({
            "settings": { "theme": "paper", "fontSize": 15 },
            "fav": ["web", "db"],
            "recent": { "web": 1764480000000i64 },
            "snippets": [
                { "id": "s1", "name": "Disk", "command": "df -h", "run": true },
                { "id": "s2", "name": "Mem", "command": "free -h\nuptime", "run": false }
            ],
            "tunnels": [{ "id": "t1", "name": "PG", "alias": "db", "kind": "local", "spec": "5432 localhost:5432", "autostart": true }],
            "agents": { "enabled": true, "hosts": { "web": "full", "db": "read", "x": "off" } },
            "sync": { "folder": "D:\\Sync", "auto": true, "syncedAt": 5 },
            "view": "hosts",
            "updatedAt": 42
        })
    }

    #[test]
    fn document_roundtrip() {
        let dir = tmp("rt");
        let mut c = open(&dir).unwrap();
        write(&mut c, &sample()).unwrap();
        let back = read(&c).unwrap();
        let mut want = sample();
        want["agents"]["hosts"].as_object_mut().unwrap().remove("x"); // 'off' is the absence of a row
        assert_eq!(back, want);
        assert_eq!(count(&c, "snippets"), 2);

        // rewriting replaces rather than appends
        let mut smaller = sample();
        smaller["snippets"] = json!([]);
        write(&mut c, &smaller).unwrap();
        assert_eq!(count(&c, "snippets"), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_database_reads_defaults() {
        let dir = tmp("empty");
        let c = open(&dir).unwrap();
        let doc = read(&c).unwrap();
        assert_eq!(
            doc["agents"]["enabled"], false,
            "agent access off by default"
        );
        assert_eq!(doc["snippets"], json!([]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_json_files_once() {
        let dir = tmp("mig");
        std::fs::write(dir.join("hostdeck.json"), sample().to_string()).unwrap();
        std::fs::write(
            dir.join("agent-log.jsonl"),
            "{\"ts\":1,\"client\":\"c\",\"tool\":\"list_hosts\",\"host\":\"\",\"detail\":\"\",\"ok\":true,\"summary\":\"\"}\nnot json\n{\"ts\":2,\"client\":\"c\",\"tool\":\"run_command\",\"host\":\"web\",\"detail\":\"id\",\"ok\":false,\"summary\":\"denied\"}\n",
        )
        .unwrap();
        let c = open(&dir).unwrap();
        assert_eq!(read(&c).unwrap()["settings"]["theme"], "paper");
        let log = read_log(&c, 10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0]["tool"], "run_command", "newest first");
        assert!(dir.join("hostdeck.json.migrated").exists() && !dir.join("hostdeck.json").exists());
        drop(c);
        // a second open must not re-import or fail
        let c = open(&dir).unwrap();
        assert_eq!(read_log(&c, 10).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_bad_values_via_constraints() {
        let dir = tmp("chk");
        let c = open(&dir).unwrap();
        let bad = c.execute(
            "INSERT INTO agent_hosts (alias, access) VALUES ('h', 'root')",
            [],
        );
        assert!(
            bad.is_err(),
            "CHECK constraint must reject unknown access levels"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
