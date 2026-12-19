# Security Review: Hostdeck 0.1.0

| | |
|---|---|
| **Date** | 2026-11-30 |
| **Commit reviewed** | `ab579b9` (all features, before fixes) |
| **Fixes** | `c991c69` |
| **Scope** | Rust backend (`src-tauri/src/*`), web UI (`ui/*`), Tauri capabilities/CSP, MCP server (`hostdeck mcp`), CI/release workflows, dependencies |
| **Method** | Manual code review against the threat model below, dependency audit (`cargo audit`, RustSec DB, 1591 advisories), vendored-library inspection, regression tests for every fix |
| **Result** | 1 high, 3 medium, 2 low fixed; 4 risks accepted and documented; 0 known-vulnerable dependencies |

## 1. System overview

Hostdeck is a Tauri 2 desktop app. A Rust process owns the sensitive operations. It edits `~/.ssh/config`, spawns `ssh`, `ssh-keygen` and shells in PTYs, runs SFTP and tunnels, and reads and writes local files. A system webview renders the UI, which drives the Rust side through Tauri IPC commands. The same binary started as `hostdeck mcp` is a stdio MCP server for AI agents. It shares only `hostdeck.json`, the activity log and the backend modules, and it has no UI.

Authentication is never implemented by Hostdeck. It always delegates to OpenSSH, so keys, the agent, `known_hosts` and ProxyJump behave as in a terminal. Hostdeck stores no passwords or private keys.

## 2. Threat model

| Actor / input | Trust | Can reach |
|---|---|---|
| Local user at the keyboard | trusted | everything |
| Remote server output (terminal bytes, OSC sequences, SFTP file names, listing metadata) | **untrusted** | xterm.js renderer, file panels, download paths |
| Pasted `ssh …` commands, PuTTY registry sessions, `~/.ssh/config` written by other tools | **semi-trusted** (user may paste from the internet) | host form → `~/.ssh/config` |
| AI agent via MCP | **untrusted by default**, limited by user policy | MCP tools only |
| Sync folder (cloud drive / Git) | **untrusted storage** | encrypted bundle only |
| Other local processes as the same OS user | out of scope (same privileges as the app) | — |

Assets: SSH private keys and agent identities, server shells, local files, `~/.ssh/config` integrity, synced data.

## 3. Findings

| ID | Severity | Title | Status |
|---|---|---|---|
| HD-01 | **High** | MCP file tools could read and write any local path | Fixed `c991c69` |
| HD-02 | Medium | OSC 8 hyperlinks from a server bypassed the link policy | Fixed `c991c69` |
| HD-03 | Medium | Server-supplied file names could escape the download folder on Windows | Fixed `c991c69` |
| HD-04 | Medium | Host fields accepted leading `-` and shell metacharacters | Fixed `c991c69` |
| HD-05 | Low | `read_public_key` name check allowed Windows drive-relative names | Fixed `c991c69` |
| HD-06 | Low | CI/release actions referenced by mutable tags | Fixed `c991c69` |
| HD-07 | Info | Webview compromise equals local code execution | Accepted, mitigated |
| HD-08 | Info | "Full" agent access is arbitrary remote command execution | Accepted, by design |
| HD-09 | Info | Session logs may contain secrets printed by servers | Accepted, opt-in |
| HD-10 | Info | Transitive dependency advisories (unmaintained/unsound) | Accepted, monitored |

Severity reflects the impact in this app's threat model (CVSS-style: attack vector, privileges needed, impact).

---

### HD-01: MCP file tools could read and write any local path (High)

**Where:** `src-tauri/src/mcp.rs`, `download_file` and `upload_file`.

**Issue:** `local_path` went to the filesystem unchecked.
- `download_file` only needs **Read** access to a remote host. A Read grant could therefore overwrite any file the user can write, such as `~/.bashrc`, the Windows Startup folder, or `~/.ssh/authorized_keys`. That turns "read-only on a server" into local code execution.
- `upload_file` with **Full** access could copy local secrets such as `~/.ssh/id_ed25519` to the remote host.
- Both bypass the agent client's own file-permission prompts, because the MCP server does the I/O.

**Exploit sketch:** a prompt-injected instruction in a file the agent reads causes this call:
`download_file{host:"web", remote_path:"/tmp/x", local_path:"C:/Users/<u>/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup/x.bat"}`.

**Fix:** all local paths are confined to one agent folder, `Documents/Hostdeck/agent-files`, which the Agents view shows.
- Relative paths resolve inside it, and absolute paths must point inside it.
- `..` components are refused.
- Paths are canonicalised, which resolves symlinks, before the prefix check.
- Upload sources must already exist.

**Regression test:** `mcp::tests::agent_file_paths_are_confined`.

### HD-02: OSC 8 hyperlinks bypassed the link policy (Medium)

**Where:** `ui/app.js`, terminal setup.

**Issue:** plain-text URLs went through our handler (http/https only, Ctrl+click, opened in the OS browser). But xterm.js 5.5 also renders OSC 8 hyperlinks that a server emits, and its default handler shows `confirm()` and then calls `window.open()` with **any scheme**. This was confirmed in `ui/vendor/xterm.js`. A malicious or compromised server could present innocent-looking text linking to `file:`, custom protocol handlers, or a new webview window.

**Fix:** set `term.options.linkHandler` to the shared `openLink()` with `allowNonHttpProtocols: false`.

`openLink()` does three things:
1. It requires Ctrl or Cmd.
2. It parses the link with `URL` and allows only `http:` and `https:`.
3. It opens the link through the opener plugin, whose default scope is limited to http(s), mailto and tel.

### HD-03: Server file names could escape the download folder on Windows (Medium)

**Where:** `src-tauri/src/sftp.rs`, `local_join`. It builds a local path from a name returned by the SFTP server.

**Issue:** only `/`, `\` and `..` were rejected. On Windows, `PathBuf::join("C:\\dl", "C:evil.bat")` resolves to the **drive-relative** `C:evil.bat`, outside the chosen folder. A name such as `report.txt:payload` writes an NTFS alternate data stream. A hostile server could plant either by listing such a file and waiting for the user to download it.

**Fix:** the name must be exactly one `Normal` path component. It must not contain `/ \ : NUL`, and it must not be only dots or spaces. The joined path's parent must equal the target folder.

**Regression test:** `sftp::tests::local_join_rejects_traversal`.

### HD-04: Host fields accepted option and shell syntax (Medium)

**Where:** `src-tauri/src/sshconfig.rs`, `validate`.

**Issue:** newline and quote injection were already blocked, so no new config directives could be added. However, HostName, User and ProxyJump accepted values like `-oProxyCommand=…` or `` u`id` ``. ssh implements ProxyJump by re-invoking itself with the jump host on the command line. OpenSSH has also had user/host-name metacharacter issues before: CVE-2023-51385, fixed in 9.6, where shell metacharacters in names reached `%u`/`%h` expansions in ProxyCommand and similar options. Values reach this form from pasted commands and PuTTY imports, which a user may copy from untrusted sources.

**Fix:** HostName and hops are limited to `[A-Za-z0-9._:\[\]%-]` with no leading `-`. User may not contain whitespace, control characters or shell metacharacters, and may not start with `-`. ProxyJump must be comma-separated `[ssh://][user@]host[:port]` hops or `none`. The UI enforces the same rules for instant feedback.

**Regression tests:** `rejects_injection_and_bad_input` and `accepts_real_world_values` (IPv6, scoped link-local, `%h` tokens, `DOMAIN\user`).

### HD-05: Weak key-name check in `read_public_key` (Low)

`read_public_key` rejected only `/`, `\` and a leading `.`. On Windows a name like `C:x` is drive-relative. Impact is limited to reading an arbitrary `*.pub` file. It now uses the strict `[A-Za-z0-9._-]` charset with no leading `.` or `-`, the same as `keygen_session`.

### HD-06: Actions referenced by mutable tags (Low)

The CI and release workflows used `@v4`/`@v2`/`@stable`. A compromised or retargeted tag would run attacker code with `contents: write` in the release job. All actions are now pinned to full commit SHAs, with the tag kept as a comment for Dependabot. Annotated tags were resolved to their peeled commit. A `cargo audit` job was added to CI.

### HD-07: Webview compromise equals local code execution (Accepted)

The IPC surface intentionally includes `open_local` and `write_session` (a shell), local file listing and SFTP transfers, so script execution inside the webview equals code execution as the user. Controls that keep this from being reachable:
- **CSP** `default-src 'self'` with no remote script, style or connect origins.
- **No HTML sinks.** There is no `innerHTML`, `eval` or `new Function` in `ui/app.js`. All server-, config- and agent-supplied strings go through `textContent` via the `h()` builder.
- **Terminal output** is rendered by xterm.js, which treats it as text.
- **Capabilities** allow only `core:default`, `opener:default` and `dialog:default`.

Recommendation (future): split capabilities so terminal-only windows cannot call file commands.

### HD-08: Full agent access is remote code execution (Accepted, by design)

`run_command` with Full access runs arbitrary commands as the configured remote user. Controls in place:
- Agent access is off by default, with a master switch.
- Access is granted per host, and Full requires a confirmation dialog.
- The policy is re-read on every call, so revocation is immediate.
- ssh runs in BatchMode, so agents can never answer password or host-key prompts.
- Output is capped at 64 KB, and timeouts are at most 600 s.
- Every call, including denied ones, is written to `agent-log.jsonl` and shown live.
- Agent permissions are excluded from sync.

Users should prefer Read, and grant Full only to hosts and users with limited privileges.

### HD-09: Session logs may contain secrets (Accepted)

Session logging is opt-in per session and writes raw output to `Documents/Hostdeck/logs`. Anything a server prints, such as tokens or `cat` of a key, ends up in that file with normal user permissions. Typed passwords are not echoed by servers, so they are not logged. The UI shows a REC indicator while logging.

### HD-10: Dependency advisories (Accepted, monitored)

`cargo audit` on the 511 crates in `Cargo.lock` found **no vulnerabilities**. It reported 6 warnings, all transitive through Tauri's Linux GTK/D-Bus stack, none in Hostdeck code, and none with an available fix:

| Crate | Advisory | Kind | Pulled in by |
|---|---|---|---|
| glib 0.18.5 | RUSTSEC-2024-0429 / GHSA-wrw7-89jp-8q8g | unsound (`VariantStrIter`) | gtk → tao/wry/tauri (Linux only) |
| proc-macro-error 1.0.4 | RUSTSEC-2024-0370 | unmaintained | glib-macros (build time) |
| zvariant 5.15.1, zvariant_derive, zbus_names | RUSTSEC-2026-0370/0371/0372 | unmaintained | zbus → tauri-plugin-opener (Linux D-Bus) |
| chrono 0.4.45 | RUSTSEC-2026-0543 | unmaintained | build/dev tooling |

Hostdeck does not call the affected glib API, and glib is not in the Windows build (`cargo tree -i glib --target x86_64-pc-windows-msvc` is empty). The fix (glib 0.20) needs Tauri to move off gtk-rs 0.18, so the matching Dependabot alert is dismissed as tolerable risk until then. The CI `audit` job fails on any future vulnerability, and Dependabot tracks upgrades. The vendored front-end libraries (xterm 5.5.0, addon-fit 0.10.0, addon-search 0.15.0, addon-web-links 0.11.0) have no known advisories as of this review.

### HD-11: WSL hosts (`list_wsl_hosts`, `wsl:<distro>:<alias>`) (Accepted)

On Windows the app lists hosts from each WSL distro's `~/.ssh/config` (via `wsl.exe -l -q` and `wsl.exe -d <distro> -e sh -c "cat ~/.ssh/config"`) and connects with `wsl.exe -d <distro> -e ssh -- <alias>`. The distro config is user-owned, same trust as the Windows one. Controls:
- `sshconfig::ssh_cmd` routes to WSL only when both distro and alias pass `is_safe_alias` (`[A-Za-z0-9._-]`, no leading `-`). Anything else is a plain Windows alias after `--`. `-e` bypasses the distro's shell.
- WSL hosts are read-only. `save` rejects aliases starting with `wsl:`, so a Windows host cannot pose as one. The UI hides edit, delete and key install for them.
- AI agents can use them only when shared. Policy is keyed by the full `wsl:<distro>:<alias>`, so sharing a WSL host never grants a same-named Windows host, or the reverse. The MCP server starts WSL only when a WSL host is shared. `run_command` arguments reach the distro's ssh unchanged through `wsl.exe -e` (verified with quotes, `$`, backticks and backslashes).
- Killing `wsl.exe` also kills the Linux-side ssh, so closing a tab, tunnel or SFTP session leaves nothing running.

**Regression tests:** `wsl_hosts_are_prefixed_and_routed_through_wsl`, `access_levels` (WSL keys).

### HD-12: Update check (`api.github.com`) (Accepted)

On startup the UI fetches `https://api.github.com/repos/AkhlaqShaikh1/hostdeck/releases/latest` (CSP `connect-src` allows only that origin besides IPC). The request carries no app data. Only `tag_name` is used: it must match `^v?\d+\.\d+\.\d+$`, is shown with `textContent`, and the download link is built from the fixed releases URL, never taken from the response. A spoofed or hostile response can at most show a false "new version" notice that opens the real releases page. Failures are silent. The check can be turned off in Settings (`updateCheck`).

**Regression tests:** none automated (frontend has no test harness). Verified by hand: newer tag shows the notice, same or older tag shows nothing, offline is silent.

### HD-13: Interactive agent commands (`run_interactive`) (Accepted, user-approved)

Added in 0.4.0. An agent can ask to run a command that needs a TTY or the user's input, typically `sudo` with a password prompt. Threats considered: an agent (or a prompt injection it read) getting root without the user noticing, capturing the password, or approving its own request.
- Off by default. It needs the agent master switch, Full access on the host, and a separate "Allow interactive commands" switch that asks for confirmation. Agent permissions stay out of sync.
- `hostdeck mcp` only inserts a row into `agent_requests` (in hostdeck.db). It never spawns ssh for these. Commands over 4000 bytes or containing NUL are refused before queuing.
- The GUI shows each request in a modal with the client name, host and full command, rendered with `textContent`. **Deny has focus**, so an Enter meant for a terminal never approves. Esc and closing the dialog both deny.
- Approval goes through `agent_request_run(id)`. Host and command are read from the database, never from the webview. The policy is checked again at that moment, and a downgrade in the meantime denies the request. `claim_request` moves `pending` to `running` atomically, so a request runs at most once. Requests older than 15 minutes, or expired by the agent's timeout, cannot be claimed.
- The command runs as `ssh -t -- <alias> <command>` in a normal visible tab. The user types any password there. The agent gets the exit code and the last 64 KB of output, with escape sequences removed. Passwords are not echoed, so they are not in the output. Anything else the user types into that tab and the server echoes **is** returned to the agent, and the approval dialog says so.
- The tab banner strips control characters from agent-supplied text before writing it to xterm.
- Every call, including refusals, is written to `agent_log` with the command as `detail`.

Residual risk: once approved, the command runs with whatever privileges the user unlocks, such as `sudo`. The user must read the command before approving. The approval is the control.

**Regression tests:** `mcp::tests::interactive_requests_need_opt_in_and_user_approval`, `db::tests::agent_requests_lifecycle`, `db::tests::migrates_v1_database_to_v2`, `pty::tests::plain_text_strips_terminal_codes`. Plus an end-to-end run with the built `hostdeck mcp` and the GUI driven over CDP: approve, deny, Esc, policy downgrade, timeout, and logging.

### HD-14: macOS self-update and installers (Accepted)

Added after 0.4.1. The app is ad-hoc signed and not notarized, so there is no Apple signature to check. Integrity rests on TLS to GitHub and the GitHub release itself. Threats considered: the webview steering a download to another URL, a tampered or truncated download, a wrong app replacing Hostdeck, and a failed swap leaving no app.
- `self_update` takes no arguments. Rust fetches `releases/latest` from the GitHub API with `/usr/bin/curl --proto =https --proto-redir =https`, so the webview can only start an update, never choose what is installed.
- `update::pick_release` accepts only a strict `x.y.z` tag newer than the running version, an asset URL under `https://github.com/AkhlaqShaikh1/hostdeck/releases/download/` without `..` or whitespace, and a 64-hex `sha256:` digest from the API. Anything else is refused.
- The download is checked with `shasum -a 256` against that digest. The extracted `Info.plist` must name the bundle id `dev.local.hostdeck`. All arguments are passed to `Command` without a shell.
- The new bundle is extracted next to the old one, so both renames stay on one volume. If the second rename fails, the old app is put back. A translocated (read-only) app is refused.
- The user confirms before the download, because the restart closes sessions and tunnels.
- `install.sh` and the Homebrew cask download the same asset over HTTPS. The script checks the `.sha256` file from the same release, which catches corruption, not a hostile release. The cask uses `sha256 :no_check` because it tracks the latest release, and its `postflight` removes the quarantine flag.

Residual risk: whoever can publish a release in this repository can ship code that self-update installs. That was already true for every manual download. Developer ID signing and notarization would add an Apple-checked signature.

**Regression tests:** `update::tests::picks_only_a_newer_checked_release`, `update::tests::rejects_hostile_release_data`, `update::tests::finds_the_app_bundle`. The download and swap are not tested automatically (they need macOS and a real release).

## 4. Controls verified as working

- **`~/.ssh/config` writes** validate every field, refuse newlines and quotes (which would allow directive injection), back up to `config.bak`, and preserve unknown lines. *Tests:* `sshconfig::tests::*`.
- **Every ssh spawn** puts the destination after `--`, so an alias can never be parsed as an option.
- **Arguments are always passed as argv.** Secrets are never put in arguments: ssh-keygen passphrases are typed into a PTY. The only shell string (PowerShell copy-id on Windows) interpolates a strict-charset alias and a quote-escaped path.
- **Non-interactive ssh** (tunnels, SFTP, MCP) uses `BatchMode=yes`, so nothing hangs on hidden prompts.
- **Sync** uses XChaCha20-Poly1305 with a random 192-bit nonce per write and an Argon2id key from the passphrase (minimum 8 characters, default parameters m=19 MiB, t=2). The key is kept only in memory. The bundle is authenticated, so tampering is detected. *Test:* `sync::tests::roundtrip_and_wrong_passphrase`.
- **App state** is written atomically (temp file and rename).
- **The MCP protocol layer** rejects calls before spawning any process, and logs commands and paths but never file contents. *Tests:* `mcp::tests::*`, plus an end-to-end stdio test against the built binary.
- **The SFTP protocol path** was tested against OpenSSH's `sftp-server`. *Test:* `sftp::tests::sftp_roundtrip_against_sftp_server`.

## 5. Recommendations (not yet implemented)

1. Optional per-call approval prompt for agent `run_command` too. The GUI↔MCP channel now exists (`agent_requests`, see HD-13).
2. Split Tauri capabilities per window and scope `opener` reveal paths.
3. Code-sign Windows and macOS release artifacts, and publish SHA-256 checksums with releases.
4. Let users raise the Argon2 cost for sync.
5. Re-run this review for every minor release, and on any new IPC command or MCP tool.
