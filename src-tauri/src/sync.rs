//! Encrypted sync of app data (snippets, tunnels, settings, favorites) through a folder the user
//! picks (a cloud drive or Git checkout). The bundle is XChaCha20-Poly1305 encrypted with a key
//! derived from a passphrase via Argon2id. The key is only kept in memory.
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::PathBuf, sync::Mutex};
use tauri::State;

pub const FILE_NAME: &str = "hostdeck-sync.json";

#[derive(Default)]
pub struct SyncKey(Mutex<Option<([u8; 16], [u8; 32])>>); // (salt, key)

#[derive(Serialize, Deserialize)]
struct Bundle {
    format: String,
    salt: String,
    nonce: String,
    data: String,
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b)
}

fn derive(pass: &str, salt: &[u8; 16]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    // Pinned explicitly (Argon2id v19, m=19 MiB, t=2, p=1): a changed library default must
    // never make existing sync files undecryptable. See compat tests.
    let params = Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| e.to_string())?;
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), salt, &mut key)
        .map_err(|e| e.to_string())?;
    Ok(key)
}

fn seal(salt: &[u8; 16], key: &[u8; 32], doc: &Value) -> Result<String, String> {
    let nonce = random::<24>()?;
    let data = XChaCha20Poly1305::new(key.into())
        .encrypt(
            &XNonce::from(nonce),
            serde_json::to_vec(doc)
                .map_err(|e| e.to_string())?
                .as_slice(),
        )
        .map_err(|_| "encryption failed".to_string())?;
    serde_json::to_string_pretty(&Bundle {
        format: "hostdeck-sync-v1".into(),
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        data: B64.encode(data),
    })
    .map_err(|e| e.to_string())
}

fn open(
    text: &str,
    pass: Option<&str>,
    cached: Option<([u8; 16], [u8; 32])>,
) -> Result<(Value, [u8; 16], [u8; 32]), String> {
    let b: Bundle =
        serde_json::from_str(text).map_err(|_| "not a Hostdeck sync file".to_string())?;
    if b.format != "hostdeck-sync-v1" {
        return Err(format!("unsupported sync format {}", b.format));
    }
    let salt: [u8; 16] = B64
        .decode(&b.salt)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or("corrupt sync file")?;
    let nonce = B64.decode(&b.nonce).map_err(|_| "corrupt sync file")?;
    let data = B64.decode(&b.data).map_err(|_| "corrupt sync file")?;
    if nonce.len() != 24 {
        return Err("corrupt sync file".into());
    }
    let key = match (pass, cached) {
        (Some(p), _) => derive(p, &salt)?,
        (None, Some((s, k))) if s == salt => k,
        _ => return Err("locked".into()),
    };
    let plain = XChaCha20Poly1305::new((&key).into())
        .decrypt(
            &XNonce::try_from(nonce.as_slice()).map_err(|_| "corrupt sync file")?,
            data.as_slice(),
        )
        .map_err(|_| "Wrong passphrase, or the file was changed".to_string())?;
    let doc = serde_json::from_slice(&plain).map_err(|_| "corrupt sync payload".to_string())?;
    Ok((doc, salt, key))
}

fn bundle_path(folder: &str) -> Result<PathBuf, String> {
    let dir = PathBuf::from(folder);
    if !dir.is_dir() {
        return Err("Sync folder does not exist".into());
    }
    Ok(dir.join(FILE_NAME))
}

/// Unlock with a passphrase. If the folder has no bundle yet, the passphrase starts a new one.
#[tauri::command]
pub fn sync_unlock(
    key: State<'_, SyncKey>,
    folder: String,
    passphrase: String,
) -> Result<bool, String> {
    if passphrase.chars().count() < 8 {
        return Err("Use a passphrase of at least 8 characters".into());
    }
    let path = bundle_path(&folder)?;
    let (salt, k, existed) = match std::fs::read_to_string(&path) {
        Ok(text) => {
            let (_, salt, k) = open(&text, Some(&passphrase), None)?;
            (salt, k, true)
        }
        Err(_) => {
            let salt = random::<16>()?;
            (salt, derive(&passphrase, &salt)?, false)
        }
    };
    *key.0.lock().unwrap() = Some((salt, k));
    Ok(existed)
}

#[tauri::command]
pub fn sync_lock(key: State<'_, SyncKey>) {
    key.0.lock().unwrap().take();
}

#[tauri::command]
pub fn sync_push(key: State<'_, SyncKey>, folder: String, doc: Value) -> Result<(), String> {
    let (salt, k) = key.0.lock().unwrap().ok_or("locked")?;
    let text = seal(&salt, &k, &doc)?;
    let path = bundle_path(&folder)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Returns the decrypted document, or null when the folder has no bundle yet.
#[tauri::command]
pub fn sync_pull(key: State<'_, SyncKey>, folder: String) -> Result<Value, String> {
    let cached = *key.0.lock().unwrap();
    let Ok(text) = std::fs::read_to_string(bundle_path(&folder)?) else {
        return Ok(Value::Null);
    };
    let (doc, ..) = open(&text, None, cached)?;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_passphrase() {
        let salt = random::<16>().unwrap();
        let key = derive("correct horse battery", &salt).unwrap();
        let doc = serde_json::json!({ "snippets": [{ "name": "df", "command": "df -h" }] });
        let text = seal(&salt, &key, &doc).unwrap();
        assert!(!text.contains("df -h"), "payload must be encrypted");

        let (back, ..) = open(&text, Some("correct horse battery"), None).unwrap();
        assert_eq!(back, doc);
        let (back, ..) = open(&text, None, Some((salt, key))).unwrap();
        assert_eq!(back, doc);
        assert!(open(&text, Some("wrong passphrase!"), None).is_err());
        assert_eq!(open(&text, None, None).unwrap_err(), "locked");

        let mut tampered: Bundle = serde_json::from_str(&text).unwrap();
        tampered.data = B64.encode(b"garbage-garbage-garbage");
        assert!(open(
            &serde_json::to_string(&tampered).unwrap(),
            Some("correct horse battery"),
            None
        )
        .is_err());
    }
}

/// Files written by earlier versions must stay readable: these values were produced with
/// argon2 0.5 + chacha20poly1305 0.10 (Hostdeck 0.1.1) and must never change.
#[cfg(test)]
mod compat {
    const KEY_HEX: &str = "9b8c177ee1f3a2c86601e85c026b06a30159b69e8d31170ef52ed45f264b415e";
    const BUNDLE_V011: &str = r#"{"data":"Wq/0EmtLxEs82xDQ/RvZxCtxLr4nb7+NoG3JCft5V5P/eTmKTaQMGToWgfwGXNplIB7OWlgYTxf5ydatJIZxuQ==","format":"hostdeck-sync-v1","nonce":"VuyLv6W35a6ur8Iuz0Jx829fR5qz01Xe","salt":"AQIDBAUGBwgJCgsMDQ4PEA=="}"#;

    #[test]
    fn key_derivation_is_stable() {
        let salt: [u8; 16] = core::array::from_fn(|i| i as u8 + 1);
        let key = super::derive("hostdeck test vector", &salt).unwrap();
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, KEY_HEX);
    }

    #[test]
    fn decrypts_bundle_from_0_1_1() {
        let (doc, ..) = super::open(BUNDLE_V011, Some("hostdeck test vector"), None).unwrap();
        assert_eq!(doc["snippets"][0]["command"], "df -h");
    }
}
