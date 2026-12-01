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
    pub proxy_jump: String,
    pub forward_agent: String,
    pub server_alive_interval: String,
    pub local_forwards: Vec<String>,
    pub remote_forwards: Vec<String>,
    /// Stored as a `# hostdeck: group=<name>` comment inside the block; ssh ignores it.
    pub group: String,
}

const FIELDS: [&str; 7] = [
    "HostName",
    "User",
    "Port",
    "IdentityFile",
    "ProxyJump",
    "ForwardAgent",
    "ServerAliveInterval",
];
const GROUP_TAG: &str = "# hostdeck: group=";
const WSL: &str = "wsl:";

impl Host {
    fn field(&self, key: &str) -> &str {
        match key {
            "HostName" => &self.host_name,
            "User" => &self.user,
            "Port" => &self.port,
            "IdentityFile" => &self.identity_file,
            "ProxyJump" => &self.proxy_jump,
            "ForwardAgent" => &self.forward_agent,
            "ServerAliveInterval" => &self.server_alive_interval,
            _ => unreachable!("unknown field {key}"),
        }
    }
    fn field_mut(&mut self, key: &str) -> &mut String {
        match key {
            "HostName" => &mut self.host_name,
            "User" => &mut self.user,
            "Port" => &mut self.port,
            "IdentityFile" => &mut self.identity_file,
            "ProxyJump" => &mut self.proxy_jump,
            "ForwardAgent" => &mut self.forward_agent,
            "ServerAliveInterval" => &mut self.server_alive_interval,
            _ => unreachable!("unknown field {key}"),
        }
    }
    fn multi_mut(&mut self, key: &str) -> Option<&mut Vec<String>> {
        match key.to_ascii_lowercase().as_str() {
            "localforward" => Some(&mut self.local_forwards),
            "remoteforward" => Some(&mut self.remote_forwards),
            _ => None,
        }
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default(),
    )
}

pub fn ssh_dir() -> PathBuf {
    home().join(".ssh")
}

pub fn path() -> PathBuf {
    ssh_dir().join("config")
}

/// Aliases used outside the config (e.g. on a command line) must be this conservative.
pub fn is_safe_alias(a: &str) -> bool {
    !a.is_empty()
        && !a.starts_with('-')
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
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
    for line in &b.lines {
        if let Some(g) = line.trim().strip_prefix(GROUP_TAG) {
            h.group = g.trim().to_string();
            continue;
        }
        let Some((k, v)) = key_val(line) else {
            continue;
        };
        if let Some(f) = FIELDS.iter().find(|f| f.eq_ignore_ascii_case(k)) {
            let slot = h.field_mut(f);
            if slot.is_empty() {
                *slot = unquote(v).to_string(); // first value wins, like ssh
            }
        } else if let Some(list) = h.multi_mut(k) {
            list.push(v.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    Some(h)
}

/// Replace every `key` line with one line per value (forwards can repeat).
fn set_multi(lines: &mut Vec<String>, key: &str, vals: &[String]) {
    let first = lines
        .iter()
        .position(|l| key_val(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
    lines.retain(|l| !key_val(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
    let at = first.unwrap_or_else(|| {
        lines
            .iter()
            .rposition(|l| !l.trim().is_empty())
            .map_or(0, |i| i + 1)
    });
    for (i, v) in vals.iter().enumerate() {
        lines.insert(at + i, format!("    {key} {v}"));
    }
}

fn set_group(lines: &mut Vec<String>, group: &str) {
    lines.retain(|l| !l.trim().starts_with(GROUP_TAG));
    if !group.is_empty() {
        lines.insert(0, format!("    {GROUP_TAG}{group}"));
    }
}

fn apply(lines: &mut Vec<String>, h: &Host) {
    set_group(lines, &h.group);
    for f in FIELDS {
        set_field(lines, f, h.field(f));
    }
    set_multi(lines, "LocalForward", &h.local_forwards);
    set_multi(lines, "RemoteForward", &h.remote_forwards);
}

/// `[bind:]port host:port` as used by LocalForward/RemoteForward.
pub fn valid_forward(spec: &str) -> bool {
    let parts: Vec<&str> = spec.split_whitespace().collect();
    let ok_part = |p: &str| {
        let port = p.rsplit(':').next().unwrap_or("");
        port.parse::<u16>().is_ok_and(|n| n > 0)
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-:[]*".contains(c))
    };
    parts.len() == 2 && ok_part(parts[0]) && parts[1].contains(':') && ok_part(parts[1])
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
    if h.alias.starts_with(WSL) {
        return Err("Aliases starting with wsl: are reserved for WSL hosts".into());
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
    // Defense in depth: values can come from a pasted ssh command or a PuTTY import. Refuse a
    // leading '-' (option injection when ssh re-invokes itself for ProxyJump) and shell
    // metacharacters, which no real host or user name needs.
    let host_ok = |s: &str| {
        !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-:[]%".contains(c))
    };
    if !host_ok(&h.host_name) {
        return Err(
            "HostName may only use letters, digits and . _ - : [ ] % and must not start with -"
                .into(),
        );
    }
    if h.user.starts_with('-')
        || h.user.contains(|c: char| {
            c.is_whitespace() || c.is_control() || "'\"`$;&|<>(){}*?!#".contains(c)
        })
    {
        return Err(
            "User must be one word without shell characters and must not start with -".into(),
        );
    }
    let jump_ok = h.proxy_jump.is_empty()
        || h.proxy_jump == "none"
        || h.proxy_jump.split(',').all(|hop| {
            let hop = hop.strip_prefix("ssh://").unwrap_or(hop);
            let (user, host) = hop.rsplit_once('@').unwrap_or(("", hop));
            !host.is_empty()
                && host_ok(host)
                && !user.starts_with('-')
                && user
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        });
    if !jump_ok {
        return Err(
            "ProxyJump must be [user@]host[:port], comma-separated for several hops".into(),
        );
    }
    if !["", "yes", "no"].contains(&h.forward_agent.as_str()) {
        return Err("ForwardAgent must be yes or no".into());
    }
    if !h.server_alive_interval.is_empty() && h.server_alive_interval.parse::<u32>().is_err() {
        return Err("ServerAliveInterval must be a number of seconds".into());
    }
    if let Some(bad) = h
        .local_forwards
        .iter()
        .chain(&h.remote_forwards)
        .find(|f| !valid_forward(f))
    {
        return Err(format!(
            "Invalid forward '{bad}'. Use: [bind:]port host:port"
        ));
    }
    if h.group.contains(['\r', '\n', '"']) {
        return Err("Group must not contain newlines or quotes".into());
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

/// Hosts from a WSL distro's ~/.ssh/config, keyed `wsl:<distro>:<alias>` so they never clash
/// with Windows aliases. Read-only: the app never writes a distro's config.
pub fn wsl_hosts(distro: &str, text: &str) -> Vec<Host> {
    if !is_safe_alias(distro) {
        return vec![];
    }
    parse(text)
        .iter()
        .filter_map(host_of)
        .filter(|h| is_safe_alias(&h.alias))
        .map(|h| Host {
            alias: format!("{WSL}{distro}:{}", h.alias),
            group: format!("WSL: {distro}"),
            ..h
        })
        .collect()
}

/// Program and leading args that run ssh for `alias`, plus the alias ssh itself should get.
/// A `wsl:<distro>:<alias>` host runs the distro's own ssh, so its config, keys and agent apply.
pub fn ssh_cmd(alias: &str) -> (Vec<&str>, &str) {
    match alias.strip_prefix(WSL).and_then(|r| r.split_once(':')) {
        Some((distro, a)) if is_safe_alias(distro) && is_safe_alias(a) => {
            (vec!["wsl.exe", "-d", distro, "-e", "ssh"], a)
        }
        _ => (vec!["ssh"], alias),
    }
}

/// Add (original = None) or update/rename the host whose alias is `original`.
pub fn save(path: &Path, original: Option<&str>, host: &Host) -> Result<(), String> {
    let mut host = host.clone();
    host.alias = host.alias.trim().to_string();
    for f in FIELDS {
        *host.field_mut(f) = host.field(f).trim().to_string();
    }
    host.group = host.group.trim().to_string();
    for list in [&mut host.local_forwards, &mut host.remote_forwards] {
        *list = list
            .iter()
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|s| !s.is_empty())
            .collect();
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
            apply(&mut b.lines, &host);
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
            apply(&mut lines, &host);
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
    fn wsl_hosts_are_prefixed_and_routed_through_wsl() {
        let hosts = wsl_hosts(
            "Ubuntu",
            "Host web
    HostName 1.2.3.4
Host bad:name
    HostName x
Host *
    User me
",
        );
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].alias, "wsl:Ubuntu:web");
        assert_eq!(hosts[0].host_name, "1.2.3.4");
        assert_eq!(hosts[0].group, "WSL: Ubuntu");
        assert!(wsl_hosts(
            "-d",
            "Host web
"
        )
        .is_empty());

        assert_eq!(
            ssh_cmd("wsl:Ubuntu:web"),
            (vec!["wsl.exe", "-d", "Ubuntu", "-e", "ssh"], "web")
        );
        assert_eq!(ssh_cmd("web"), (vec!["ssh"], "web"));
        // anything not a clean distro/alias pair stays a plain (Windows) alias
        assert_eq!(ssh_cmd("wsl:-x:web").0, ["ssh"]);
        assert_eq!(ssh_cmd("wsl:Ubuntu:-oProxyCommand=x").0, ["ssh"]);

        let h = Host {
            alias: "wsl:Ubuntu:web".into(),
            host_name: "h".into(),
            ..Default::default()
        };
        assert!(save(&tmp("wsl-reserved", ""), None, &h).is_err());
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
                host_name: "-oProxyCommand=calc".into(),
                ..base.clone()
            },
            Host {
                host_name: "h;touch x".into(),
                ..base.clone()
            },
            Host {
                user: "-l".into(),
                ..base.clone()
            },
            Host {
                user: "u$(id)".into(),
                ..base.clone()
            },
            Host {
                proxy_jump: "-oProxyCommand=calc".into(),
                ..base.clone()
            },
            Host {
                proxy_jump: "ok,-evil".into(),
                ..base.clone()
            },
            Host {
                proxy_jump: "u`x`@host".into(),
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
    fn group_jump_and_forwards() {
        let p = tmp(
            "extra",
            "Host db\n    HostName 10.0.0.5\n    LocalForward 5432 localhost:5432\n    Compression yes\n    LocalForward 6379 localhost:6379\n",
        );
        let mut h = list(&p).unwrap()[0].clone();
        assert_eq!(
            h.local_forwards,
            ["5432 localhost:5432", "6379 localhost:6379"]
        );
        h.group = "Prod EU".into();
        h.proxy_jump = "bastion".into();
        h.forward_agent = "yes".into();
        h.local_forwards = vec!["127.0.0.1:15432  localhost:5432".into()];
        h.remote_forwards = vec!["9000 localhost:3000".into()];
        save(&p, Some("db"), &h).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert_eq!(
            text,
            "Host db\n    # hostdeck: group=Prod EU\n    HostName 10.0.0.5\n    LocalForward 127.0.0.1:15432 localhost:5432\n    Compression yes\n    ProxyJump bastion\n    ForwardAgent yes\n    RemoteForward 9000 localhost:3000\n"
        );
        let back = &list(&p).unwrap()[0];
        assert_eq!(back.group, "Prod EU");
        assert_eq!(back.local_forwards, ["127.0.0.1:15432 localhost:5432"]);

        for bad in [
            Host {
                local_forwards: vec!["5432".into()],
                ..h.clone()
            },
            Host {
                local_forwards: vec!["5432 localhost:5432; rm".into()],
                ..h.clone()
            },
            Host {
                proxy_jump: "a b".into(),
                ..h.clone()
            },
            Host {
                forward_agent: "maybe".into(),
                ..h.clone()
            },
            Host {
                group: "x\nProxyCommand y".into(),
                ..h.clone()
            },
        ] {
            assert!(save(&p, Some("db"), &bad).is_err(), "{bad:?}");
        }
        assert!(is_safe_alias("web-1.eu_2") && !is_safe_alias("-o") && !is_safe_alias("a;b"));
    }

    #[test]
    fn accepts_real_world_values() {
        let p = tmp("good", "");
        for (i, (host_name, user, jump)) in [
            ("203.0.113.24", "root", ""),
            ("server-1.example.com", "deploy.bot", "bastion"),
            (
                "[2001:db8::1]",
                "ops",
                "jump@bastion.example.com:2222,inner",
            ),
            ("fe80::1%eth0", "my_user", "ssh://ops@203.0.113.9:22"),
            ("%h.internal", "CORP\\alice", "none"),
        ]
        .into_iter()
        .enumerate()
        {
            let h = Host {
                alias: format!("h{i}"),
                host_name: host_name.into(),
                user: user.into(),
                proxy_jump: jump.into(),
                ..Default::default()
            };
            save(&p, None, &h).unwrap_or_else(|e| panic!("{host_name}/{user}/{jump}: {e}"));
        }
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
