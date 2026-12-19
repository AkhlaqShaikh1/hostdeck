//! macOS self-update. A browser download is quarantined and the ad-hoc signed app is then
//! killed at launch, but a file fetched here with the system `curl` carries no quarantine flag.
//! Release, URL and checksum come from the GitHub API in Rust, never from the webview.

use std::path::{Path, PathBuf};
use std::process::Command;

const API: &str = "https://api.github.com/repos/AkhlaqShaikh1/hostdeck/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/AkhlaqShaikh1/hostdeck/releases/download/";
/// Built by the release workflow from the signed Hostdeck.app (macOS runners are arm64).
pub const ASSET: &str = "Hostdeck_aarch64.app.tar.gz";
const BUNDLE_ID: &str = "<string>dev.local.hostdeck</string>";

#[derive(Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
}

fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut it = v.strip_prefix('v').unwrap_or(v).split('.').map(|p| p.parse().ok());
    let r = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(r)
}

/// The release to install, if it is newer than `current`. Every field is checked: the URL must
/// point at this repository's release downloads and the digest must be a SHA-256 hex string.
pub fn pick_release(json: &serde_json::Value, current: &str) -> Result<Option<Release>, String> {
    let tag = json["tag_name"].as_str().unwrap_or_default();
    let new = parse_version(tag).ok_or("the latest release has no valid version tag")?;
    let cur = parse_version(current).ok_or("invalid current version")?;
    if new <= cur {
        return Ok(None);
    }
    let asset = json["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|a| a["name"] == ASSET))
        .ok_or("the latest release has no macOS update file")?;
    let url = asset["browser_download_url"].as_str().unwrap_or_default();
    if !url.starts_with(DOWNLOAD_PREFIX) || url.contains("..") || url.chars().any(|c| c.is_whitespace()) {
        return Err("unexpected download URL".into());
    }
    let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the update file has no SHA-256 digest".into());
    }
    Ok(Some(Release {
        version: format!("{}.{}.{}", new[0], new[1], new[2]),
        url: url.into(),
        sha256: sha256.to_ascii_lowercase(),
    }))
}

/// `/Applications/Hostdeck.app` from `.../Hostdeck.app/Contents/MacOS/hostdeck`.
pub fn bundle_of(exe: &Path) -> Result<PathBuf, String> {
    let bundle = exe.ancestors().nth(3).ok_or("not running from an app bundle")?;
    if bundle.extension().is_none_or(|e| e != "app") {
        return Err("not running from an app bundle".into());
    }
    if bundle.to_string_lossy().contains("/AppTranslocation/") {
        return Err("macOS is running Hostdeck from a read-only copy. Move it to Applications and run `xattr -dr com.apple.quarantine` on it first".into());
    }
    Ok(bundle.to_path_buf())
}

fn run(cmd: &mut Command) -> Result<Vec<u8>, String> {
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

fn curl() -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "300"]);
    c
}

fn install(bundle: &Path) -> Result<String, String> {
    let json = run(curl().args(["-H", "Accept: application/vnd.github+json", "--", API]))?;
    let json: serde_json::Value = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    let Some(rel) = pick_release(&json, env!("CARGO_PKG_VERSION"))? else {
        return Err("Hostdeck is up to date".into());
    };
    // next to the bundle, so the final renames stay on one volume
    let parent = bundle.parent().ok_or("app bundle has no parent folder")?;
    let tmp = parent.join(".hostdeck-update");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir(&tmp)
        .map_err(|e| format!("cannot write to {}: {e}. Download the update from Releases", parent.display()))?;
    let result = (|| {
        let file = tmp.join(ASSET);
        run(curl().arg("-o").arg(&file).arg("--").arg(&rel.url))?;
        let sum = String::from_utf8_lossy(&run(Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&file))?)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if sum != rel.sha256 {
            return Err("the download does not match its checksum".to_string());
        }
        run(Command::new("/usr/bin/tar").arg("-xzf").arg(&file).arg("-C").arg(&tmp))?;
        let new = tmp.join("Hostdeck.app");
        let plist = std::fs::read_to_string(new.join("Contents/Info.plist")).map_err(|e| e.to_string())?;
        if !plist.contains(BUNDLE_ID) {
            return Err("the download is not a Hostdeck app".into());
        }
        let old = tmp.join("old.app");
        std::fs::rename(bundle, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&new, bundle) {
            let _ = std::fs::rename(&old, bundle);
            return Err(e.to_string());
        }
        Ok(rel.version.clone())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Downloads and installs the latest release over the running app. The UI restarts afterwards.
#[tauri::command]
pub async fn self_update() -> Result<String, String> {
    if !cfg!(target_os = "macos") {
        return Err("self-update is only available on macOS".into());
    }
    let bundle = bundle_of(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    tauri::async_runtime::spawn_blocking(move || install(&bundle))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) {
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, url: &str, digest: &str) -> serde_json::Value {
        json!({ "tag_name": tag, "assets": [
            { "name": "Hostdeck_0.5.0_aarch64.dmg", "browser_download_url": "https://github.com/AkhlaqShaikh1/hostdeck/releases/download/v0.5.0/x.dmg" },
            { "name": ASSET, "browser_download_url": url, "digest": digest },
        ]})
    }
    const URL: &str = "https://github.com/AkhlaqShaikh1/hostdeck/releases/download/v0.5.0/Hostdeck_aarch64.app.tar.gz";
    const SHA: &str = "sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    #[test]
    fn picks_only_a_newer_checked_release() {
        let r = pick_release(&release("v0.5.0", URL, SHA), "0.4.1").unwrap().unwrap();
        assert_eq!(r.version, "0.5.0");
        assert_eq!(r.url, URL);
        assert_eq!(r.sha256, SHA[7..].to_ascii_lowercase());
        assert_eq!(pick_release(&release("v0.4.1", URL, SHA), "0.4.1").unwrap(), None);
        assert_eq!(pick_release(&release("v0.3.9", URL, SHA), "0.4.1").unwrap(), None);
        assert_eq!(pick_release(&release("v0.10.0", URL, SHA), "0.9.9").unwrap().unwrap().version, "0.10.0");
    }

    #[test]
    fn rejects_hostile_release_data() {
        for tag in ["", "latest", "v1.2", "v1.2.3.4", "v1.2.3-rc1"] {
            assert!(pick_release(&release(tag, URL, SHA), "0.4.1").is_err(), "{tag}");
        }
        for url in [
            "https://evil.example/Hostdeck_aarch64.app.tar.gz",
            "http://github.com/AkhlaqShaikh1/hostdeck/releases/download/v0.5.0/a.tar.gz",
            "https://github.com/AkhlaqShaikh1/hostdeck/releases/download/../../other/a.tar.gz",
            "https://github.com/AkhlaqShaikh1/hostdeck/releases/download/v0.5.0/a b",
            "https://github.com/AkhlaqShaikh1/hostdeck-evil/releases/download/v0.5.0/a.tar.gz",
        ] {
            assert!(pick_release(&release("v0.5.0", url, SHA), "0.4.1").is_err(), "{url}");
        }
        for digest in ["", "md5:abc", "sha256:xyz", &SHA[..70]] {
            assert!(pick_release(&release("v0.5.0", URL, digest), "0.4.1").is_err(), "{digest}");
        }
        assert!(pick_release(&json!({ "tag_name": "v0.5.0", "assets": [] }), "0.4.1").is_err());
    }

    #[test]
    fn finds_the_app_bundle() {
        let b = bundle_of(Path::new("/Applications/Hostdeck.app/Contents/MacOS/hostdeck")).unwrap();
        assert_eq!(b, Path::new("/Applications/Hostdeck.app"));
        assert!(bundle_of(Path::new("/usr/local/bin/hostdeck")).is_err());
        assert!(bundle_of(Path::new("/private/var/folders/x/AppTranslocation/1/d/Hostdeck.app/Contents/MacOS/hostdeck")).is_err());
    }
}
