//! Read/edit Host blocks in ~/.ssh/config. Untouched lines are preserved verbatim.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Host {
    pub alias: String,
    pub host_name: String,
    pub user: String,
    pub port: String,
    pub identity_file: String,
}

const FIELDS: [&str; 4] = ["HostName", "User", "Port", "IdentityFile"];

impl Host {
    fn field(&self, key: &str) -> &str {
        match key {
            "HostName" => &self.host_name,
            "User" => &self.user,
            "Port" => &self.port,
            _ => &self.identity_file,
        }
    }
    fn field_mut(&mut self, key: &str) -> &mut String {
        match key {
            "HostName" => &mut self.host_name,
            "User" => &mut self.user,
            "Port" => &mut self.port,
            _ => &mut self.identity_file,
        }
    }
}

pub fn path() -> PathBuf {
    let home =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    PathBuf::from(home).join(".ssh").join("config")
}

struct Block {
    header: Option<String>, // None = lines before the first Host/Match
    lines: Vec<String>,
}

fn key_val(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let i = t.find(|c: char| c.is_whitespace() || c == '=')?;
    let (k, rest) = t.split_at(i);
    Some((
        k,
        rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=')
            .trim(),
    ))
}

fn unquote(v: &str) -> &str {
    v.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(v)
}

fn parse(text: &str) -> Vec<Block> {
    let mut blocks = vec![Block {
        header: None,
        lines: vec![],
    }];
    for line in text.lines() {
        if let Some((k, _)) = key_val(line) {
            if k.eq_ignore_ascii_case("host") || k.eq_ignore_ascii_case("match") {
                blocks.push(Block {
                    header: Some(line.to_string()),
                    lines: vec![],
                });
                continue;
            }
        }
        blocks.last_mut().unwrap().lines.push(line.to_string());
    }
    blocks
}

fn render(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        for l in b.header.iter().chain(b.lines.iter()) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

/// Alias of a plain single-pattern `Host x` block; wildcard and Match blocks are not editable hosts.
fn alias_of(b: &Block) -> Option<&str> {
    let (k, v) = key_val(b.header.as_deref()?)?;
    let mut pats = v.split_whitespace();
    let a = pats.next()?;
    (k.eq_ignore_ascii_case("host") && pats.next().is_none() && !a.contains(['*', '?', '!']))
        .then_some(a)
}

fn host_of(b: &Block) -> Option<Host> {
    let mut h = Host {
        alias: alias_of(b)?.to_string(),
        ..Default::default()
    };
    for (k, v) in b.lines.iter().filter_map(|l| key_val(l)) {
        if let Some(f) = FIELDS.iter().find(|f| f.eq_ignore_ascii_case(k)) {
            let slot = h.field_mut(f);
            if slot.is_empty() {
                *slot = unquote(v).to_string(); // first value wins, like ssh
            }
        }
    }
    Some(h)
}

fn set_field(lines: &mut Vec<String>, key: &str, val: &str) {
    let val = if val.contains(char::is_whitespace) {
        format!("\"{val}\"")
    } else {
        val.to_string()
    };
    let pos = lines
        .iter()
        .position(|l| key_val(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
    match pos {
        Some(i) if val.is_empty() => {
            lines.remove(i);
        }
        Some(i) => {
            let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
            lines[i] = format!("{indent}{key} {val}");
        }
        None if val.is_empty() => {}
        None => {
            let at = lines
                .iter()
                .rposition(|l| !l.trim().is_empty())
                .map_or(0, |i| i + 1);
            lines.insert(at, format!("    {key} {val}"));
        }
    }
}

fn validate(h: &Host) -> Result<(), String> {
    if h.alias.is_empty()
        || h.alias.starts_with('-')
        || h.alias
            .contains(|c: char| c.is_whitespace() || "*?!#\"".contains(c))
    {
        return Err("Alias must be one word without * ? ! # \" or a leading -".into());
    }
    if h.host_name.is_empty() {
        return Err("HostName is required".into());
    }
    // A newline would let a field inject arbitrary ssh options (e.g. ProxyCommand).
    if FIELDS
        .iter()
        .any(|f| h.field(f).contains(['\r', '\n', '"']))
    {
        return Err("Fields must not contain newlines or quotes".into());
    }
    if !h.port.is_empty() && h.port.parse::<u16>().map_or(true, |p| p == 0) {
        return Err("Port must be 1-65535".into());
    }
    Ok(())
}

fn read(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        r => r,
    }
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    if path.exists() {
        fs::copy(path, path.with_extension("bak")).map_err(|e| format!("backup failed: {e}"))?;
    } else if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(path, text).map_err(|e| e.to_string())
}

pub fn list(path: &Path) -> io::Result<Vec<Host>> {
    Ok(parse(&read(path)?).iter().filter_map(host_of).collect())
}

/// Add (original = None) or update/rename the host whose alias is `original`.
pub fn save(path: &Path, original: Option<&str>, host: &Host) -> Result<(), String> {
    let mut host = host.clone();
    host.alias = host.alias.trim().to_string();
    for f in FIELDS {
        *host.field_mut(f) = host.field(f).trim().to_string();
    }
    validate(&host)?;
    let mut blocks = parse(&read(path).map_err(|e| e.to_string())?);
    if original != Some(host.alias.as_str())
        && blocks.iter().any(|b| alias_of(b) == Some(&host.alias))
    {
        return Err(format!("Host '{}' already exists", host.alias));
    }
    match original {
        Some(orig) => {
            let b = blocks
                .iter_mut()
                .find(|b| alias_of(b) == Some(orig))
                .ok_or(format!("Host '{orig}' not found"))?;
            if orig != host.alias {
                b.header = Some(format!("Host {}", host.alias));
            }
            for f in FIELDS {
                set_field(&mut b.lines, f, host.field(f));
            }
        }
        None => {
            let last = blocks.last_mut().unwrap();
            if last
                .lines
                .last()
                .map_or(last.header.is_some(), |l| !l.trim().is_empty())
            {
                last.lines.push(String::new()); // blank line between blocks
            }
            let mut lines = vec![];
            for f in FIELDS {
                set_field(&mut lines, f, host.field(f));
            }
            blocks.push(Block {
                header: Some(format!("Host {}", host.alias)),
                lines,
            });
        }
    }
    write(path, &render(&blocks))
}

pub fn delete(path: &Path, alias: &str) -> Result<(), String> {
    let mut blocks = parse(&read(path).map_err(|e| e.to_string())?);
    let i = blocks
        .iter()
        .position(|b| alias_of(b) == Some(alias))
        .ok_or(format!("Host '{alias}' not found"))?;
    blocks.remove(i);
    write(path, &render(&blocks))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# my config\nHost alpha\n    HostName 1.2.3.4\n    Port 2222\n    User root\n    IdentitiesOnly yes\n\nHost *\n    ServerAliveInterval 30\n\nHost beta\n    HostName 5.6.7.8\n";

    fn tmp(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hostdeck-test-{name}"));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config");
        fs::write(&p, text).unwrap();
        p
    }

    #[test]
    fn roundtrip_untouched_is_verbatim() {
        assert_eq!(render(&parse(SAMPLE)), SAMPLE);
    }

    #[test]
    fn lists_only_plain_hosts() {
        let hosts = list(&tmp("list", SAMPLE)).unwrap();
        assert_eq!(
            hosts.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(),
            ["alpha", "beta"]
        );
        assert_eq!(hosts[0].port, "2222");
        assert_eq!(hosts[0].identity_file, "");
    }

    #[test]
    fn edit_rename_add_delete() {
        let p = tmp("edit", SAMPLE);
        let mut h = list(&p).unwrap()[0].clone();
        h.alias = "sab".into();
        h.port = "".into();
        h.identity_file = "C:\\My Keys\\id".into();
        save(&p, Some("alpha"), &h).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(
            text.contains("Host sab\n")
                && !text.contains("Port 2222")
                && text.contains("IdentitiesOnly yes")
        );
        assert!(text.contains("IdentityFile \"C:\\My Keys\\id\""));
        assert_eq!(list(&p).unwrap()[0].identity_file, "C:\\My Keys\\id");
        assert_eq!(fs::read_to_string(p.with_extension("bak")).unwrap(), SAMPLE);

        let new = Host {
            alias: "box".into(),
            host_name: "9.9.9.9".into(),
            user: "me".into(),
            ..Default::default()
        };
        save(&p, None, &new).unwrap();
        assert!(fs::read_to_string(&p)
            .unwrap()
            .ends_with("    HostName 5.6.7.8\n\nHost box\n    HostName 9.9.9.9\n    User me\n"));
        assert!(save(&p, None, &new).is_err(), "duplicate alias");

        delete(&p, "beta").unwrap();
        assert_eq!(
            list(&p)
                .unwrap()
                .iter()
                .map(|h| h.alias.as_str())
                .collect::<Vec<_>>(),
            ["sab", "box"]
        );
        assert!(fs::read_to_string(&p)
            .unwrap()
            .contains("Host *\n    ServerAliveInterval 30"));
    }

    #[test]
    fn rejects_injection_and_bad_input() {
        let p = tmp("bad", SAMPLE);
        let base = Host {
            alias: "x".into(),
            host_name: "h".into(),
            ..Default::default()
        };
        for bad in [
            Host {
                host_name: "h\n    ProxyCommand evil".into(),
                ..base.clone()
            },
            Host {
                alias: "a b".into(),
                ..base.clone()
            },
            Host {
                alias: "-oProxyCommand=x".into(),
                ..base.clone()
            },
            Host {
                port: "99999".into(),
                ..base.clone()
            },
            Host {
                host_name: " ".into(),
                ..base.clone()
            },
        ] {
            assert!(save(&p, None, &bad).is_err(), "{bad:?}");
        }
        assert_eq!(fs::read_to_string(&p).unwrap(), SAMPLE);
    }

    #[test]
    fn add_to_missing_file() {
        let p = std::env::temp_dir()
            .join("hostdeck-test-missing")
            .join("config");
        let _ = fs::remove_file(&p);
        save(
            &p,
            None,
            &Host {
                alias: "a".into(),
                host_name: "h".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "Host a\n    HostName h\n");
    }
}
