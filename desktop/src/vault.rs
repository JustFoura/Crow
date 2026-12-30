//! Envelope encryption backed by the operating system's credential store.
//!
//! Only a single random 256-bit master key is placed in the OS keyring
//! (Secret Service on Linux, Keychain on macOS, Credential Manager on Windows)
//! — the same envelope-encryption pattern Chromium and Brave use for `os_crypt`.
//! Profile files (history, open tabs, settings, download records) are encrypted
//! locally with AES-256-GCM using a fresh 96-bit nonce on every write.
//!
//! Plaintext fallback is intentionally disabled: if the OS keyring cannot be
//! reached, sensitive browsing data stays in memory only for the session.

use std::{fs, path::Path};

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, OsRng, rand_core::RngCore},
};
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Serialize, de::DeserializeOwned};

const MAGIC: &[u8; 8] = b"CROWENC1";
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const KEYRING_SERVICE: &str = "crow-browser";
const KEYRING_ACCOUNT: &str = "profile-master-key-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VaultStatus {
    /// Master key is stored in the OS credential store and files are AES-256-GCM encrypted.
    Keyring { backend: &'static str },
    /// Explicitly requested ephemeral session mode (in-memory only, never touches keyring or disk).
    EphemeralMemory,
    /// Keyring could not be accessed; sensitive data is kept in memory only (no plaintext writes).
    Unavailable(String),
}

impl VaultStatus {
    pub fn is_persistent(&self) -> bool {
        matches!(self, Self::Keyring { .. })
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Keyring { backend } => format!("Encrypted with {backend} (AES-256-GCM)"),
            Self::EphemeralMemory => "In-memory session only (ephemeral mode)".into(),
            Self::Unavailable(_) => "In-memory only — OS keyring unavailable".into(),
        }
    }
}

pub struct Vault {
    key: Option<[u8; KEY_LEN]>,
    pub status: VaultStatus,
}

impl Drop for Vault {
    fn drop(&mut self) {
        if let Some(key) = &mut self.key {
            for byte in key.iter_mut() {
                // Best-effort scrub on drop.
                unsafe { std::ptr::write_volatile(byte, 0) };
            }
        }
    }
}

impl Vault {
    pub fn open() -> Self {
        if std::env::var_os("CROW_EPHEMERAL_STORAGE").is_some_and(|v| v != "0" && !v.is_empty()) {
            return Self {
                key: None,
                status: VaultStatus::EphemeralMemory,
            };
        }

        match load_or_create_keyring_key() {
            Ok(key) => Self {
                key: Some(key),
                status: VaultStatus::Keyring {
                    backend: platform_backend_name(),
                },
            },
            Err(error) => {
                eprintln!("Crow vault: OS keyring unavailable ({error:#}); keeping sensitive data in memory only.");
                Self {
                    key: None,
                    status: VaultStatus::Unavailable(error.to_string()),
                }
            }
        }
    }

    #[cfg(test)]
    pub fn with_test_key(key: [u8; KEY_LEN]) -> Self {
        Self {
            key: Some(key),
            status: VaultStatus::Keyring {
                backend: "Test Keyring",
            },
        }
    }

    pub fn can_persist(&self) -> bool {
        self.key.is_some()
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let key = self
            .key
            .as_ref()
            .ok_or_else(|| anyhow!("No encryption key available; refusing plaintext write"))?;
        encrypt_with_key(key, plaintext)
    }

    pub fn decrypt(&self, blob: &[u8]) -> Result<Vec<u8>> {
        let key = self
            .key
            .as_ref()
            .ok_or_else(|| anyhow!("No encryption key available to decrypt profile data"))?;
        decrypt_with_key(key, blob)
    }

    pub fn save_json<T: Serialize>(&self, path: &Path, value: &T) -> Result<()> {
        if !self.can_persist() {
            return Ok(());
        }
        let plaintext = serde_json::to_vec(value)?;
        let ciphertext = self.encrypt(&plaintext)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
            set_dir_private(parent);
        }
        let tmp = path.with_extension("enc.tmp");
        write_private_file(&tmp, &ciphertext)?;
        fs::rename(tmp, path)?;
        Ok(())
    }

    /// Loads an encrypted JSON file. A missing file is `Ok(None)`; an unreadable,
    /// tampered, plaintext, or malformed file is an error so callers can preserve
    /// it instead of silently replacing it with defaults.
    pub fn load_json<T: DeserializeOwned>(&self, path: &Path) -> Result<Option<T>> {
        if !self.can_persist() {
            return Ok(None);
        }
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("Could not read {}", path.display()));
            }
        };
        if !bytes.starts_with(MAGIC) {
            return Err(anyhow!(
                "{} is not a Crow encrypted file; refusing to overwrite it",
                path.display()
            ));
        }
        let plaintext = self
            .decrypt(&bytes)
            .with_context(|| format!("Could not decrypt {}", path.display()))?;
        let value = serde_json::from_slice(&plaintext)
            .with_context(|| format!("Could not parse {}", path.display()))?;
        Ok(Some(value))
    }

    /// Migrates an old plaintext JSON file into an encrypted `.enc` file and
    /// removes the plaintext copy once the encrypted copy is safely written.
    pub fn migrate_legacy_plaintext<T: DeserializeOwned + Serialize>(
        &self,
        legacy_path: &Path,
        encrypted_path: &Path,
    ) -> Result<()> {
        if !self.can_persist() || !legacy_path.is_file() || encrypted_path.is_file() {
            return Ok(());
        }
        let raw = fs::read(legacy_path)
            .with_context(|| format!("Could not read legacy plaintext {}", legacy_path.display()))?;
        let parsed: T = serde_json::from_slice(&raw).with_context(|| {
            format!(
                "Could not parse legacy plaintext {}; leaving it untouched",
                legacy_path.display()
            )
        })?;
        self.save_json(encrypted_path, &parsed).with_context(|| {
            format!(
                "Could not migrate legacy plaintext {}",
                legacy_path.display()
            )
        })?;
        fs::remove_file(legacy_path).with_context(|| {
            format!(
                "Encrypted copy was saved, but legacy plaintext {} could not be removed",
                legacy_path.display()
            )
        })
    }
}

fn platform_backend_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "OS Keyring (Secret Service)"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS Keychain"
    }
    #[cfg(target_os = "windows")]
    {
        "Windows Credential Manager"
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        "OS Credential Store"
    }
}

fn load_or_create_keyring_key() -> Result<[u8; KEY_LEN]> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .context("Failed to open OS keyring entry")?;
    match entry.get_password() {
        Ok(encoded) => {
            let decoded = STANDARD
                .decode(encoded.trim())
                .context("Stored Crow master key is not valid base64")?;
            let key: [u8; KEY_LEN] = decoded
                .try_into()
                .map_err(|_| anyhow!("Stored Crow master key has unexpected length"))?;
            Ok(key)
        }
        Err(keyring::Error::NoEntry) => {
            let mut key = [0_u8; KEY_LEN];
            OsRng.fill_bytes(&mut key);
            let encoded = STANDARD.encode(key);
            entry
                .set_password(&encoded)
                .context("Failed to store Crow master key in OS keyring")?;
            Ok(key)
        }
        Err(error) => Err(error).context("Failed to read Crow master key from OS keyring"),
    }
}

fn encrypt_with_key(key: &[u8; KEY_LEN], plaintext: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| anyhow!("Invalid AES-256-GCM key"))?;
    let mut nonce_bytes = [0_u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| anyhow!("AES-256-GCM encryption failed"))?;
    let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

fn decrypt_with_key(key: &[u8; KEY_LEN], blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < MAGIC.len() + NONCE_LEN || !blob.starts_with(MAGIC) {
        anyhow::bail!("Invalid encrypted blob header");
    }
    let nonce_bytes = &blob[MAGIC.len()..MAGIC.len() + NONCE_LEN];
    let ciphertext = &blob[MAGIC.len() + NONCE_LEN..];
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| anyhow!("Invalid AES-256-GCM key"))?;
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| anyhow!("AES-256-GCM authentication failed"))
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, bytes)?;
        Ok(())
    }
}

fn set_dir_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_aes_gcm_encryption() {
        let vault = Vault::with_test_key([42_u8; KEY_LEN]);
        let secret = br#"{"url":"https://example.com","title":"Example"}"#;
        let blob = vault.encrypt(secret).unwrap();
        assert!(blob.starts_with(MAGIC));
        assert!(!blob.windows(secret.len()).any(|w| w == secret));
        let decrypted = vault.decrypt(&blob).unwrap();
        assert_eq!(decrypted, secret);
    }

    #[test]
    fn tampered_ciphertext_fails_authentication() {
        let vault = Vault::with_test_key([7_u8; KEY_LEN]);
        let mut blob = vault.encrypt(b"sensitive cookie data").unwrap();
        let last = blob.len() - 1;
        blob[last] ^= 0xFF;
        assert!(vault.decrypt(&blob).is_err());
    }

    #[test]
    fn wrong_key_fails_decryption() {
        let v1 = Vault::with_test_key([1_u8; KEY_LEN]);
        let v2 = Vault::with_test_key([2_u8; KEY_LEN]);
        let blob = v1.encrypt(b"history entry").unwrap();
        assert!(v2.decrypt(&blob).is_err());
    }

    #[test]
    fn disk_roundtrip_is_encrypted_and_private() {
        let dir = std::env::temp_dir().join(format!(
            "crow-vault-test-{}-{}",
            std::process::id(),
            crate::store::now_unix()
        ));
        let path = dir.join("history.enc");
        let vault = Vault::with_test_key([99_u8; KEY_LEN]);
        let sample = vec![crate::store::HistoryEntry {
            id: 1,
            url: "https://secret.example.com/private?q=hello".into(),
            title: "Secret Page".into(),
            query: Some("hello".into()),
            visited_at: 123456,
            tab_id: 7,
        }];
        vault.save_json(&path, &sample).unwrap();

        let raw = fs::read(&path).unwrap();
        assert!(raw.starts_with(MAGIC));
        assert!(!raw.windows(18).any(|w| w == b"secret.example.com"));
        assert!(!raw.windows(11).any(|w| w == b"Secret Page"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded: Vec<crate::store::HistoryEntry> = vault.load_json(&path).unwrap().unwrap();
        assert_eq!(loaded, sample);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_none_but_corrupt_or_plaintext_is_error() {
        let dir = std::env::temp_dir().join(format!(
            "crow-vault-invalid-test-{}-{}",
            std::process::id(),
            crate::store::now_unix()
        ));
        fs::create_dir_all(&dir).unwrap();
        let vault = Vault::with_test_key([17_u8; KEY_LEN]);

        let missing: Option<Vec<crate::store::HistoryEntry>> =
            vault.load_json(&dir.join("missing.enc")).unwrap();
        assert!(missing.is_none());

        let plaintext = dir.join("plaintext.enc");
        fs::write(&plaintext, br#"[{"url":"https://example.com"}]"#).unwrap();
        let plaintext_error = vault
            .load_json::<Vec<crate::store::HistoryEntry>>(&plaintext)
            .unwrap_err()
            .to_string();
        assert!(plaintext_error.contains("not a Crow encrypted file"));

        let corrupt = dir.join("corrupt.enc");
        let mut blob = vault.encrypt(b"{}").unwrap();
        let last = blob.len() - 1;
        blob[last] ^= 0xFF;
        fs::write(&corrupt, blob).unwrap();
        let corrupt_error = vault
            .load_json::<Vec<crate::store::HistoryEntry>>(&corrupt)
            .unwrap_err()
            .to_string();
        assert!(corrupt_error.contains("Could not decrypt"));

        let _ = fs::remove_dir_all(&dir);
    }
}
