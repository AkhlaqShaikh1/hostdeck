# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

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
- App data moved to `hostdeck.json` in the app config folder (migrated automatically from the first version).
