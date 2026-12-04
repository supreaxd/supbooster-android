//! Credential encryption for the Linux port.
//!
//! Windows used DPAPI, which is tied to the logged-in user. On Linux the
//! equivalent threat model is "other local users must not read the file", so
//! tokens are encrypted with ChaCha20-Poly1305 using a random 256-bit key
//! stored next to the configuration with mode 0600. Any process running as
//! the same user can read that key - exactly like DPAPI for the same user.

use std::io::Write;
use std::path::PathBuf;

use base64::prelude::BASE64_STANDARD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

const ENC_PREFIX: &str = "enc:v1:";

fn key_path() -> PathBuf {
    crate::paths::config_dir().join("secret.key")
}

fn load_key() -> Option<[u8; 32]> {
    let bytes = std::fs::read(key_path()).ok()?;
    if bytes.len() != 32 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Some(key)
}

fn load_or_create_key() -> Option<[u8; 32]> {
    if let Some(key) = load_key() {
        return Some(key);
    }

    let path = key_path();
    let mut key = [0u8; 32];
    getrandom::getrandom(&mut key).ok()?;

    let parent = path.parent()?;
    std::fs::create_dir_all(parent).ok()?;

    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.write(true).create_new(true).mode(0o600);
    }
    #[cfg(not(unix))]
    {
        options.write(true).create_new(true);
    }
    match options.open(&path) {
        Ok(mut file) => {
            file.write_all(&key).ok()?;
            file.sync_all().ok();
            Some(key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // Another instance won the race; use its key.
            load_key()
        }
        Err(_) => None,
    }
}

fn encrypt_with_key(key: &[u8; 32], plaintext: &str) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let mut nonce_bytes = [0u8; 12];
    getrandom::getrandom(&mut nonce_bytes).map_err(|e| format!("RNG error: {e}"))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_bytes())
        .map_err(|_| "encryption failed".to_string())?;

    let mut payload = Vec::with_capacity(nonce_bytes.len() + ciphertext.len());
    payload.extend_from_slice(&nonce_bytes);
    payload.extend_from_slice(&ciphertext);
    Ok(format!("{ENC_PREFIX}{}", BASE64_STANDARD.encode(payload)))
}

fn decrypt_with_key(key: &[u8; 32], ciphertext: &str) -> Option<String> {
    let encoded = ciphertext.strip_prefix(ENC_PREFIX)?;
    let payload = BASE64_STANDARD.decode(encoded).ok()?;
    if payload.len() < 12 + 16 {
        return None;
    }
    let (nonce_bytes, sealed) = payload.split_at(12);
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce_bytes), sealed)
        .ok()?;
    String::from_utf8(plaintext).ok()
}

pub fn encrypt_string(plaintext: &str) -> String {
    if plaintext.trim().is_empty() {
        return plaintext.to_string();
    }
    // Never double-encrypt a value that could not be decrypted (for example
    // after a lost key file). Keeping the original ciphertext allows recovery
    // if the correct key is restored later.
    if plaintext.starts_with("enc:") {
        return plaintext.to_string();
    }
    match load_or_create_key() {
        Some(key) => match encrypt_with_key(&key, plaintext) {
            Ok(value) => value,
            Err(e) => {
                crate::logger::log_warn(&format!(
                    "Credential encryption failed ({e}); storing the value unencrypted."
                ));
                plaintext.to_string()
            }
        },
        None => {
            crate::logger::log_warn("Credential key unavailable; storing the value unencrypted.");
            plaintext.to_string()
        }
    }
}

pub fn decrypt_string(ciphertext: &str) -> String {
    if !ciphertext.starts_with("enc:") {
        return ciphertext.to_string();
    }
    let Some(key) = load_key() else {
        crate::logger::log_warn(
            "Credential key file is missing or invalid; encrypted values cannot be decrypted. \
             Restore ~/.config/SupBoost/secret.key to recover them.",
        );
        return ciphertext.to_string();
    };
    decrypt_with_key(&key, ciphertext).unwrap_or_else(|| {
        // Includes values encrypted by the Windows DPAPI build, which cannot
        // be read on Linux. Returning the ciphertext keeps the failure visible
        // instead of silently blanking the account credential.
        ciphertext.to_string()
    })
}

const STEAM_CODE_CHARS: &[u8] = b"23456789BCDFGHJKMNPQRTVWXY";

/// Steam Guard TOTP kod üretimi (shared_secret'den).
/// Steam'in özel alfabetini kullanır: 23456789BCDFGHJKMNPQRTVWXY
pub fn steam_guard_code(shared_secret_b64: &str) -> String {
    let secret = match BASE64_STANDARD.decode(shared_secret_b64) {
        Ok(s) => s,
        Err(_) => return String::new(),
    };

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 30)
        .unwrap_or(0);

    let time_bytes = timestamp.to_be_bytes();

    // HMAC-SHA1
    use hmac::{Hmac, Mac};
    use sha1::Sha1;
    type HmacSha1 = Hmac<Sha1>;

    let mut mac = match <HmacSha1 as Mac>::new_from_slice(&secret) {
        Ok(m) => m,
        Err(_) => return String::new(),
    };
    mac.update(&time_bytes);
    let result = mac.finalize();
    let code_bytes = result.into_bytes();

    // Dynamic truncation
    let offset = (code_bytes[19] & 0x0f) as usize;
    let mut truncated = ((code_bytes[offset] as u32 & 0x7f) << 24)
        | ((code_bytes[offset + 1] as u32 & 0xff) << 16)
        | ((code_bytes[offset + 2] as u32 & 0xff) << 8)
        | (code_bytes[offset + 3] as u32 & 0xff);

    truncated %= 1_000_000;

    // Encode with Steam alphabet
    let mut code = String::with_capacity(5);
    let mut val = truncated;
    for _ in 0..5 {
        code.push(STEAM_CODE_CHARS[(val % 26) as usize] as char);
        val /= 26;
    }

    code.chars().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_steam_guard_code_format() {
        // Test with a known shared secret (this is a test value, not real)
        let code = steam_guard_code("MzQxNDgzMjY2MzQyNzE=");
        assert_eq!(code.len(), 5);
        assert!(code.chars().all(|c| STEAM_CODE_CHARS.contains(&(c as u8))));
    }

    #[test]
    fn chacha_roundtrip() {
        let key = [7u8; 32];
        let encrypted = encrypt_with_key(&key, "refresh-token-value").unwrap();
        assert!(encrypted.starts_with(ENC_PREFIX));
        assert_eq!(
            decrypt_with_key(&key, &encrypted).as_deref(),
            Some("refresh-token-value")
        );

        let wrong_key = [8u8; 32];
        assert!(decrypt_with_key(&wrong_key, &encrypted).is_none());
    }
}
