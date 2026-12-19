# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project uses [Semantic Versioning](https://semver.org/).

## [0.4.2] - 2026-12-19

### Added

- macOS self-update: the "new version" notice has an **Update** button that downloads the release, checks its SHA-256, replaces the app and restarts. The download has no quarantine flag, so the app is not killed at launch.
- macOS install without a browser: `curl -fsSL https://raw.githubusercontent.com/AkhlaqShaikh1/hostdeck/main/install.sh | sh`, or the Homebrew cask in this repository (`brew tap akhlaqshaikh1/hostdeck https://github.com/AkhlaqShaikh1/hostdeck`).
- Releases include `Hostdeck_aarch64.app.tar.gz` and its `.sha256`, which the installer and self-update use.

### Fixed

- The macOS app bundle is now ad-hoc signed after it is assembled. Before, it had only the linker's signature, and `codesign --verify --deep --strict` failed.
- The README documents the `xattr -dr com.apple.quarantine` step that macOS needs after a browser download.

## [0.4.1] - 2026-12-19

### Fixed

- Right-click and Ctrl+V paste work on macOS, where the webview blocked clipboard reads.
- A dropped network, such as a VPN disconnect, is now detected within about 45 seconds. ssh sends keepalives (`ServerAliveInterval 15`), so the session ends and auto-reconnect starts.
- Auto-reconnect keeps retrying while the network is still down, with a growing delay (up to 10 attempts). After that, the Reconnect button shows.

## [0.4.0] - 2026-12-07

### Added

- Ctrl+C copies when terminal text is selected and still sends `^C` otherwise. Ctrl+V pastes.
- Asks before pasting several lines into a shell without bracketed paste. Toggle in Settings.
- Agents can ask to run interactive commands, such as `sudo` with a password, through the new `run_interactive` MCP tool. You approve each one in Hostdeck, and it runs in a new tab where you type the password. The agent gets only the output. It is off by default; turn on "Allow interactive commands" in Agents. It needs Full access on the host.

### Fixed

- Right-click copy now shows the "Copied" toast and reports clipboard errors.

## [0.3.1] - 2026-12-01

### Fixed

- The sidebar showed the word "null" above the WSL section when the Windows `~/.ssh/config` had no hosts.

## [0.3.0] - 2026-12-01

### Added

- Update notice: on startup Hostdeck asks GitHub for the latest release and shows a "Download" prompt when a newer version exists. Turn it off in Settings.

### Changed

- WSL hosts get their own read-only "WSL · <distro>" section below "This PC" and show their plain name with a distro tag elsewhere. A WSL host identical to a Windows host (same name, address, user and port) is shown once.

## [0.2.0] - 2026-12-01

### Added

- WSL hosts on Windows: hosts from each WSL distro's `~/.ssh/config` show in a `WSL: <distro>` group and connect through that distro's ssh (terminal, SFTP, tunnels, AI agents). They are read-only in Hostdeck.
- The Windows `.exe` uninstaller asks whether to delete Hostdeck data (settings, session logs, agent files). `~/.ssh` is never removed.
- Release workflow can sign Windows installers with SignPath once configured (see the code signing policy in the README).

### Security

- HD-11: WSL routing only for clean `wsl:<distro>:<alias>` names, `wsl:` aliases reserved, agent policy keyed by the full WSL name.

## [0.1.1]

### Security

See [docs/security/2026-11-30-security-review.md](docs/security/2026-11-30-security-review.md).

- HD-01 (High): agent file transfers are confined to the agent folder.
- HD-02: server OSC 8 hyperlinks use the http(s)-only Ctrl+click handler.
- HD-03: unsafe server file names (Windows drive-relative names, `:` streams) are refused on download.
- HD-04: HostName/User/ProxyJump refuse a leading `-` and shell metacharacters.
- HD-05/06: strict key-name check, CI actions pinned to SHAs, `cargo audit` in CI.

### Added

- Host sidebar backed by `~/.ssh/config`, with a filter, and add, edit and delete. The file is backed up to `config.bak` before each write.
- SSH terminal tabs that run the system `ssh` in a PTY, rendered with xterm.js 5.5.0.
- Ctrl+Shift+C / Ctrl+Shift+V copy and paste.
- Command palette (Ctrl+Shift+P) with fuzzy host search and actions.
- Favorites and recent hosts, a per-host context menu (copy ssh command, duplicate, edit, delete) and a welcome screen with quick-connect tiles.
- Find in terminal (Ctrl+Shift+F), zoom (Ctrl +/-/0), tab switching (Ctrl+Tab, Ctrl+Shift+1..9) and a collapsible sidebar.
- Session status dots, a status bar (host, size, uptime), and a reconnect prompt that shows ssh's exit code.
- Settings: four terminal themes, font size, cursor style and blink, copy on select, right-click paste.
- Host form with live config preview and inline validation.
- Geist and JetBrains Mono fonts and Phosphor icons, all vendored.
- Split panes (up to 4 per tab), broadcast input, local shell tabs, tab rename and drag reorder.
- Host groups, ProxyJump, ForwardAgent, ServerAliveInterval, and Local/RemoteForward fields. Paste-an-ssh-command fill and PuTTY import.
- Snippets, background tunnels, an SSH key manager (generate, install, copy), and a known_hosts cleaner.
- Two-pane SFTP file browser over the system ssh subsystem, with progress and drag-and-drop.
- Session logging, Ctrl+click links, and auto-reconnect.
- Encrypted folder sync of app data.
- AI agent support: the `hostdeck mcp` MCP server (stdio) with per-host Read/Full access, off by default, and an activity log in the new Agents view.
- App data and the agent activity log are stored in SQLite (`hostdeck.db` in the app config folder: WAL mode, schema versioned with `user_version`). Older `hostdeck.json`, `agent-log.jsonl` and localStorage data are migrated automatically, and the old files are kept as `*.migrated`.
- Windows MSI installer: installs to Program Files (asks for admin), adds a Start-menu shortcut and an Apps & features uninstall entry, and keeps a fixed UpgradeCode so new versions upgrade in place.
