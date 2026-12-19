# Hostdeck

A small, fast desktop SSH host manager for Windows and Linux. You pick a host from the sidebar and it opens in a terminal tab, so there's no need to type `ssh <alias>` every time.

Built with [Tauri 2](https://tauri.app) (Rust) and [xterm.js](https://xtermjs.org).

## Features

- **Uses your existing `~/.ssh/config`.** Hosts you add in Hostdeck still work with plain `ssh <alias>` in any terminal.
- **Add, edit and delete hosts** (`HostName`, `User`, `Port`, `IdentityFile`). Other options, comments, `Host *` and `Match` blocks are kept exactly as written. The previous file is saved to `~/.ssh/config.bak` before every write.
- **Real terminal.** Each tab runs your system `ssh` client in a PTY (ConPTY on Windows), so vim, nano, htop, tmux, colors, mouse support and resizing all work. Keys, agent, `known_hosts`, passwords, 2FA and `ProxyJump` are handled by OpenSSH as usual.
- **Tabs and split panes.** Up to 4 panes per tab, plus broadcast typing that sends the same keystrokes to every pane. Local shell tabs, tab rename and drag reorder, auto-reconnect.
- **Command palette** (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd>) with fuzzy search across hosts, snippets and actions.
- **Host groups, ProxyJump, agent forwarding, keep-alive and Local/RemoteForward** fields. Paste an `ssh …` command to fill the form, or import from PuTTY.
- **Snippets:** saved commands you send to the focused terminal.
- **Tunnels:** background `ssh -N` port forwards with start/stop, autostart, and error reporting.
- **Files:** a two-pane SFTP browser with drag-and-drop between panes or from your file manager, and transfer progress.
- **Keys:** list your keys, generate ed25519 keys, install a public key on a server, and forget stale `known_hosts` entries.
- **Session logging** to `Documents/Hostdeck/logs`, plus <kbd>Ctrl</kbd>+click to open links.
- **Encrypted sync** of snippets, tunnels, favorites and settings through any folder, using XChaCha20-Poly1305 with an Argon2id passphrase key.
- **Update notice** when a newer release is out on GitHub (can be turned off).
- **Small.** Native binary using the system webview. No Electron, no Node.

### AI agents (MCP)

`hostdeck mcp` runs Hostdeck as a [Model Context Protocol](https://modelcontextprotocol.io) server over stdio, so Claude Code and other MCP clients can use your servers:

```sh
claude mcp add hostdeck -- "/path/to/hostdeck" mcp
```

The Agents view shows the exact command for your install. Its tools are `list_hosts`, `run_command`, `list_directory`, `read_file`, `write_file`, `download_file`, `upload_file` and `list_snippets`.

- **Off by default.** Turn on *Allow AI agents*, then share hosts one by one. **Read** allows listing, reading and downloading files. **Full** also allows running commands, writing and uploading.
- **Permissions are re-read on every call.** Turning a host off takes effect immediately.
- **No password prompts.** ssh runs in BatchMode, so shared hosts need key or agent login.
- **Everything is logged.** Every call is recorded in the `agent_log` table of `hostdeck.db` (commands and paths, never file contents) and shows up in the Agents view.

### Limits

- Tunnels and Files run `ssh` without a terminal, so they need key or agent login. Install your key from the Keys view first.
- File transfers handle single files. Zip a folder before moving it.

## Install

Download an installer from [Releases](../../releases), or build from source.

**macOS (Apple Silicon):** install with curl or Homebrew. Neither leaves the quarantine flag on the app:

```sh
curl -fsSL https://raw.githubusercontent.com/AkhlaqShaikh1/hostdeck/main/install.sh | sh
```

```sh
brew tap akhlaqshaikh1/hostdeck https://github.com/AkhlaqShaikh1/hostdeck
brew install --cask akhlaqshaikh1/hostdeck/hostdeck
```

After that, Hostdeck updates itself: when a new release is out, click **Update** in the notice.

The app is ad-hoc signed, not notarized. A browser download marks it with the quarantine flag, and macOS then kills `hostdeck` at launch (exit code 137, no dialog). This also breaks `hostdeck mcp`, so MCP clients show only "Connection closed". If you downloaded the `.dmg` with a browser, remove the flag after you move Hostdeck to Applications:

```sh
xattr -dr com.apple.quarantine /Applications/Hostdeck.app
```

### Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Windows installers (`.msi`, `-setup.exe`) are built from this repository by GitHub Actions and signed only after a maintainer approves each release.

- Committers and reviewers: [Members](https://github.com/AkhlaqShaikh1/hostdeck/graphs/contributors)
- Approvers: [Owners](https://github.com/AkhlaqShaikh1)

**Privacy:** This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Hostdeck connects only to the SSH hosts you configure. Sync writes an encrypted file to a folder you choose. On startup Hostdeck asks GitHub's public API for the latest release version to tell you about updates; this sends no data about you or your hosts and can be turned off in Settings. The installer may download Microsoft WebView2 if it is missing.

### Build from source

Prerequisites:

| OS | Needs |
|----|-------|
| Windows | [Rust](https://rustup.rs), [VS 2022 Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (C++ workload), WebView2 (preinstalled on Windows 11), OpenSSH client |
| Ubuntu/Debian | Rust, `openssh-client`, and `sudo apt install libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev` |

```sh
cargo install tauri-cli --version "^2" --locked
cargo tauri dev      # run in development
cargo tauri build    # installers in src-tauri/target/release/bundle/
```

## Development

```sh
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

Please report vulnerabilities privately (see [SECURITY.md](SECURITY.md)). Threat model and review reports are in [docs/security](docs/security/).

## License

[MIT](LICENSE). Bundled xterm.js is MIT ([ui/vendor/LICENSE-xterm](ui/vendor/LICENSE-xterm)).
