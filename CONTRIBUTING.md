# Contributing

## Setup

Install the prerequisites listed in the [README](README.md#build-from-source), then:

```sh
cargo install tauri-cli --version "^2" --locked
cargo tauri dev
```

## Before opening a PR

Run these from `src-tauri/`. CI runs the same checks on Ubuntu and Windows.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Guidelines

- **Keep the toolchain pure Rust.** No Node or npm, and no frontend framework or bundler. Frontend dependencies are vendored in `ui/vendor/`.
- **`~/.ssh/config` is the only place hosts are stored.** Changes to `src-tauri/src/sshconfig.rs` need tests. Tests must use temp files, never the real config.
- **Validate every value that is written to the SSH config.** A newline in a field could inject options like `ProxyCommand`.
- **Commits follow [Conventional Commits](https://www.conventionalcommits.org/)**, e.g. `feat: add host groups`, `fix(pty): ...`.
- **Add user-visible changes to the `Unreleased` section of [CHANGELOG.md](CHANGELOG.md).**

## Releasing

1. Bump `version` in `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`.
2. Move `Unreleased` entries in the changelog under the new version.
3. Tag and push: `git tag v0.2.0 && git push --tags`. The release workflow builds the installers into a draft GitHub release.
