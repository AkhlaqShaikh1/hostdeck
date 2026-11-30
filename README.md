# Hostdeck

A small, fast desktop SSH host manager for Windows and Linux. You pick a host from the sidebar and it opens in a terminal tab, so there's no need to type `ssh <alias>` every time.

Built with [Tauri 2](https://tauri.app) (Rust) and [xterm.js](https://xtermjs.org).

## Features

- **Uses your existing `~/.ssh/config`.** Hosts you add in Hostdeck still work with plain `ssh <alias>` in any terminal.
- **Add, edit and delete hosts** (`HostName`, `User`, `Port`, `IdentityFile`). Other options, comments, `Host *` and `Match` blocks are kept exactly as written. The previous file is saved to `~/.ssh/config.bak` before every write.
- **Real terminal.** Each tab runs your system `ssh` client in a PTY (ConPTY on Windows), so vim, nano, htop, tmux, colors, mouse support and resizing all work. Keys, agent, `known_hosts`, passwords, 2FA and `ProxyJump` are handled by OpenSSH as usual.
- **Multiple tabs** and a host filter. <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> / <kbd>V</kbd> copy and paste.
- **Small.** Native binary using the system webview. No Electron, no Node.

## Install

Download an installer from [Releases](../../releases), or build from source.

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

## License

[MIT](LICENSE). Bundled xterm.js is MIT ([ui/vendor/LICENSE-xterm](ui/vendor/LICENSE-xterm)).
