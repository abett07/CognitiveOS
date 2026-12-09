//! Authenticated at-rest encryption and tested key recovery for SQLite online backups (`SEC-02`).
//!
//! Uses `ring` (already vendored in `Cargo.lock` via `rustls`):
//! - Key derivation: PBKDF2-HMAC-SHA256 (100,000 iterations) with a 16-byte CSPRNG salt.
//! - AEAD cipher: ChaCha20-Poly1305 with a 12-byte CSPRNG nonce and versioned AAD.
//! - File format: `[magic: 8B "COGOSBK1" | salt: 16B | nonce: 12B | ciphertext+16B tag]`.
//! - Fails closed on wrong passphrase, truncated file, bad magic, or any 1-bit tamper.

use std::fs;
use std::num::NonZeroU32;
use std::path::Path;

use cognitive_contracts::{sha256_hex, ContractError};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::DurableStore;

const MAGIC: &[u8; 8] = b"COGOSBK1";
const AAD_LABEL: &[u8] = b"COGOS-ENC-BACKUP-V1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const PBKDF2_ITERS: u32 = 100_000;
const MIN_PASSPHRASE_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedBackupManifest {
    pub ciphertext_sha256: String,
    pub plaintext_sha256: String,
    pub ciphertext_bytes: usize,
    pub kdf_iterations: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedBackupRestoreReport {
    pub restored_sha256: String,
    pub restored_bytes: usize,
    pub sqlite_integrity_ok: bool,
}

fn derive_key(passphrase: &str, salt: &[u8]) -> Result<LessSafeKey, ContractError> {
    if passphrase.trim().len() < MIN_PASSPHRASE_LEN {
        return Err(ContractError::PolicyDenied {
            reason: format!(
                "backup encryption passphrase must be at least {MIN_PASSPHRASE_LEN} characters"
            ),
        });
    }
    let mut raw_key = [0u8; KEY_LEN];
    let iters = NonZeroU32::new(PBKDF2_ITERS).expect("non-zero pbkdf2 iters");
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iters,
        salt,
        passphrase.as_bytes(),
        &mut raw_key,
    );
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, &raw_key)
        .map_err(|_| ContractError::Storage("failed to initialize AEAD key".into()))?;
    Ok(LessSafeKey::new(unbound))
}

/// Takes a consistent SQLite online backup of `store`, encrypts it with ChaCha20-Poly1305,
/// writes the authenticated envelope to `dest_path`, and deletes the temporary plaintext copy.
pub fn export_encrypted_backup(
    store: &DurableStore,
    dest_path: &Path,
    passphrase: &str,
) -> Result<EncryptedBackupManifest, ContractError> {
    let tmp_dir = tempfile::tempdir().map_err(|e| ContractError::Storage(e.to_string()))?;
    let plain_path = tmp_dir.path().join("snapshot.db");
    store.backup_to_file(&plain_path)?;
    let mut plaintext =
        fs::read(&plain_path).map_err(|e| ContractError::Storage(e.to_string()))?;
    let plaintext_sha256 = sha256_hex(&plaintext);

    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut salt)
        .map_err(|_| ContractError::Storage("CSPRNG salt generation failed".into()))?;
    rng.fill(&mut nonce_bytes)
        .map_err(|_| ContractError::Storage("CSPRNG nonce generation failed".into()))?;

    let key = derive_key(passphrase, &salt)?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    key.seal_in_place_append_tag(nonce, Aad::from(AAD_LABEL), &mut plaintext)
        .map_err(|_| ContractError::Storage("AEAD encryption failed".into()))?;

    let mut envelope = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + plaintext.len());
    envelope.extend_from_slice(MAGIC);
    envelope.extend_from_slice(&salt);
    envelope.extend_from_slice(&nonce_bytes);
    envelope.extend_from_slice(&plaintext);

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| ContractError::Storage(e.to_string()))?;
    }
    fs::write(dest_path, &envelope).map_err(|e| ContractError::Storage(e.to_string()))?;

    Ok(EncryptedBackupManifest {
        ciphertext_sha256: sha256_hex(&envelope),
        plaintext_sha256,
        ciphertext_bytes: envelope.len(),
        kdf_iterations: PBKDF2_ITERS,
    })
}

/// Decrypts and authenticates an encrypted backup envelope into `dest_db_path`,
/// verifying `PRAGMA integrity_check == ok`. Fails closed with zero output on wrong key or tamper.
pub fn restore_encrypted_backup(
    enc_path: &Path,
    dest_db_path: &Path,
    passphrase: &str,
) -> Result<EncryptedBackupRestoreReport, ContractError> {
    let raw = fs::read(enc_path).map_err(|e| ContractError::Storage(e.to_string()))?;
    let header_len = MAGIC.len() + SALT_LEN + NONCE_LEN;
    if raw.len() <= header_len + 16 || &raw[..MAGIC.len()] != MAGIC {
        return Err(ContractError::InvalidState(
            "invalid or truncated encrypted backup envelope".into(),
        ));
    }

    let salt = &raw[MAGIC.len()..MAGIC.len() + SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    nonce_bytes.copy_from_slice(&raw[MAGIC.len() + SALT_LEN..header_len]);
    let mut buf = raw[header_len..].to_vec();

    let key = derive_key(passphrase, salt)?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let plaintext = key
        .open_in_place(nonce, Aad::from(AAD_LABEL), &mut buf)
        .map_err(|_| {
            ContractError::Unauthorized(
                "encrypted backup authentication failed (wrong passphrase or tampered ciphertext)"
                    .into(),
            )
        })?;

    if let Some(parent) = dest_db_path.parent() {
        fs::create_dir_all(parent).map_err(|e| ContractError::Storage(e.to_string()))?;
    }
    let tmp_out = dest_db_path.with_extension("restore.tmp");
    fs::write(&tmp_out, &*plaintext).map_err(|e| ContractError::Storage(e.to_string()))?;
    fs::rename(&tmp_out, dest_db_path).map_err(|e| ContractError::Storage(e.to_string()))?;

    let conn =
        Connection::open(dest_db_path).map_err(|e| ContractError::Storage(e.to_string()))?;
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| ContractError::Storage(e.to_string()))?;
    if check != "ok" {
        let _ = fs::remove_file(dest_db_path);
        return Err(ContractError::Storage(format!(
            "restored encrypted backup failed integrity_check: {check}"
        )));
    }

    Ok(EncryptedBackupRestoreReport {
        restored_sha256: sha256_hex(plaintext),
        restored_bytes: plaintext.len(),
        sqlite_integrity_ok: true,
    })
}
