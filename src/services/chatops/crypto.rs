//! AES-256-GCM encryption at rest and masked hint generation for ChatOps secrets (`P3-F03`).
//!
//! Security invariants:
//! - Plaintext webhook URLs and Telegram bot tokens live only in [`ChatopsSecret`], which zeroes
//!   memory on `Drop` via volatile writes and never implements `Debug`, `Display`, or `Serialize`.
//! - Every save or rotation generates a fresh 96-bit (`12`-byte) `OsRng` nonce and binds
//!   ciphertext to `fcaj-chatops-v1:endpoint:<endpoint_pid>` Associated Data (`AAD`) to prevent
//!   cross-row ciphertext transplantation.

use std::fmt;

use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use rand::{rngs::OsRng, TryRngCore};
use reqwest::Url;
use uuid::Uuid;

use crate::{
    errors::AppError,
    services::egress_guard::EgressProvider,
    settings::{wipe_bytes, ChatopsSettings, CHATOPS_KEY_BYTES},
};

pub const CHATOPS_NONCE_BYTES: usize = 12;
pub const CHATOPS_TAG_BYTES: usize = 16;

/// Zeroizing wrapper for a plaintext webhook URL or Telegram bot token.
/// Intentionally omits `Clone`, `Display`, and `Serialize`, and masks `Debug`.
pub struct ChatopsSecret(String);

impl ChatopsSecret {
    #[must_use]
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for ChatopsSecret {
    fn drop(&mut self) {
        // SAFETY: Overwriting UTF-8 bytes with 0x00 leaves valid ASCII before deallocation.
        unsafe {
            wipe_bytes(self.0.as_bytes_mut());
        }
    }
}

impl fmt::Debug for ChatopsSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatopsSecret(***)")
    }
}

/// Zeroizing wrapper for the 256-bit (`32`-byte) AES-256-GCM key used for ChatOps secrets.
pub struct ChatopsEncryptionKey([u8; CHATOPS_KEY_BYTES]);

impl ChatopsEncryptionKey {
    /// Decode `settings.chatops.encryption_key`.
    ///
    /// # Errors
    /// Returns [`AppError::ChatopsEncryptionNotConfigured`] if the key is missing or malformed.
    pub fn from_settings(settings: &ChatopsSettings) -> Result<Self, AppError> {
        let bytes = settings
            .encryption_key_bytes()
            .map_err(|_| AppError::ChatopsEncryptionNotConfigured)?;
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn from_bytes(bytes: [u8; CHATOPS_KEY_BYTES]) -> Self {
        Self(bytes)
    }
}

impl Drop for ChatopsEncryptionKey {
    fn drop(&mut self) {
        wipe_bytes(&mut self.0);
    }
}

impl fmt::Debug for ChatopsEncryptionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatopsEncryptionKey(***)")
    }
}

fn chatops_aad(endpoint_pid: Uuid) -> Vec<u8> {
    format!("fcaj-chatops-v1:endpoint:{endpoint_pid}").into_bytes()
}

/// Seal `secret` with AES-256-GCM using a fresh 12-byte `OsRng` nonce and `endpoint_pid` AAD.
///
/// # Errors
/// Returns [`AppError::Internal`] if OS RNG fails, plaintext is empty, or AEAD sealing fails.
pub fn seal_secret(
    key: &ChatopsEncryptionKey,
    endpoint_pid: Uuid,
    secret: &ChatopsSecret,
) -> Result<(Vec<u8>, Vec<u8>), AppError> {
    if secret.expose().is_empty() {
        return Err(AppError::Internal(
            "refusing to encrypt empty ChatOps secret".to_string(),
        ));
    }
    let mut nonce_bytes = [0u8; CHATOPS_NONCE_BYTES];
    OsRng
        .try_fill_bytes(&mut nonce_bytes)
        .map_err(|e| AppError::Internal(format!("OS RNG unavailable for ChatOps nonce: {e}")))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &key.0)
        .map_err(|_| AppError::Internal("invalid AES-256-GCM key length".to_string()))?;
    let aead = LessSafeKey::new(unbound);

    let mut in_out = secret.expose().as_bytes().to_vec();
    let aad = chatops_aad(endpoint_pid);
    if let Err(e) = aead.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(&aad),
        &mut in_out,
    ) {
        wipe_bytes(&mut in_out);
        return Err(AppError::Internal(format!(
            "ChatOps AES-256-GCM encryption failed: {e}"
        )));
    }

    Ok((in_out, nonce_bytes.to_vec()))
}

/// Decrypt a `chatops_endpoints` ciphertext + 12-byte nonce bound to `endpoint_pid`.
///
/// # Errors
/// Returns [`AppError::Internal`] if ciphertext/nonce lengths are invalid, AAD mismatches,
/// wrong key is supplied, or decrypted bytes are invalid/empty UTF-8.
pub fn open_secret(
    key: &ChatopsEncryptionKey,
    endpoint_pid: Uuid,
    ciphertext: &[u8],
    nonce: &[u8],
) -> Result<ChatopsSecret, AppError> {
    if ciphertext.len() <= CHATOPS_TAG_BYTES {
        return Err(AppError::Internal(
            "stored ChatOps ciphertext is too short".to_string(),
        ));
    }
    let nonce_arr: [u8; CHATOPS_NONCE_BYTES] = nonce
        .try_into()
        .map_err(|_| AppError::Internal("stored ChatOps nonce has invalid length".to_string()))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &key.0)
        .map_err(|_| AppError::Internal("invalid AES-256-GCM key length".to_string()))?;
    let aead = LessSafeKey::new(unbound);

    let mut buf = ciphertext.to_vec();
    let aad = chatops_aad(endpoint_pid);
    let pt_len = match aead.open_in_place(
        Nonce::assume_unique_for_key(nonce_arr),
        Aad::from(&aad),
        &mut buf,
    ) {
        Ok(pt) => pt.len(),
        Err(_) => {
            wipe_bytes(&mut buf);
            return Err(AppError::Internal(
                "ChatOps secret authentication failed".to_string(),
            ));
        }
    };
    buf.truncate(pt_len);
    if buf.is_empty() {
        wipe_bytes(&mut buf);
        return Err(AppError::Internal(
            "decrypted ChatOps secret was empty".to_string(),
        ));
    }
    match String::from_utf8(buf) {
        Ok(text) => Ok(ChatopsSecret(text)),
        Err(err) => {
            let mut raw = err.into_bytes();
            wipe_bytes(&mut raw);
            Err(AppError::Internal(
                "decrypted ChatOps secret is not valid UTF-8".to_string(),
            ))
        }
    }
}

/// Build a non-sensitive display hint for API responses (`secret_hint <= 120` chars).
/// Never embeds the secret token or full webhook credential.
#[must_use]
pub fn build_secret_hint(provider: EgressProvider, secret: &ChatopsSecret) -> String {
    let raw = secret.expose().trim();
    let hint = match provider {
        EgressProvider::Discord => Url::parse(raw)
            .ok()
            .and_then(|url| {
                let host = url.host_str()?;
                let id_seg = url
                    .path()
                    .strip_prefix("/api/webhooks/")?
                    .split('/')
                    .next()?;
                let prefix: String = id_seg.chars().take(4).collect();
                Some(format!("https://{host}/api/webhooks/{prefix}…/••••"))
            })
            .unwrap_or_else(|| "https://discord.com/api/webhooks/••••".to_string()),
        EgressProvider::Slack => Url::parse(raw)
            .ok()
            .and_then(|url| {
                let workspace = url.path().strip_prefix("/services/")?.split('/').next()?;
                let prefix: String = workspace.chars().take(3).collect();
                Some(format!(
                    "https://hooks.slack.com/services/{prefix}…/••••/••••"
                ))
            })
            .unwrap_or_else(|| "https://hooks.slack.com/services/••••".to_string()),
        EgressProvider::Telegram => raw
            .split_once(':')
            .map(|(bot_id, _)| format!("Bot {bot_id}:••••"))
            .unwrap_or_else(|| "Bot ••••".to_string()),
    };

    hint.chars().take(120).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip_and_tamper_resistance() {
        let key = ChatopsEncryptionKey::from_bytes([0x42; CHATOPS_KEY_BYTES]);
        let wrong_key = ChatopsEncryptionKey::from_bytes([0x99; CHATOPS_KEY_BYTES]);
        let pid_a = Uuid::new_v4();
        let pid_b = Uuid::new_v4();

        let raw_url = "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890";
        let secret = ChatopsSecret::new(raw_url);
        let dbg_secret = format!("{secret:?}");
        assert_eq!(dbg_secret, "ChatopsSecret(***)");
        assert!(!dbg_secret.contains("abcdefghijklmnopqrstuvwxyz"));
        assert_eq!(format!("{key:?}"), "ChatopsEncryptionKey(***)");

        let (ct_a, nonce_a) = seal_secret(&key, pid_a, &secret).expect("seal");
        assert_eq!(nonce_a.len(), CHATOPS_NONCE_BYTES);
        assert_ne!(ct_a, raw_url.as_bytes());

        // Different seals produce different random nonces/ciphertexts.
        let (ct_a2, nonce_a2) = seal_secret(&key, pid_a, &secret).expect("seal 2");
        assert_ne!(nonce_a, nonce_a2);
        assert_ne!(ct_a, ct_a2);

        let opened = open_secret(&key, pid_a, &ct_a, &nonce_a).expect("open");
        assert_eq!(opened.expose(), raw_url);

        // Wrong endpoint AAD (ciphertext transplantation across endpoints) must fail.
        assert!(open_secret(&key, pid_b, &ct_a, &nonce_a).is_err());

        // Wrong key must fail.
        assert!(open_secret(&wrong_key, pid_a, &ct_a, &nonce_a).is_err());

        // Tampered ciphertext must fail.
        let mut tampered = ct_a.clone();
        tampered[0] ^= 0xff;
        assert!(open_secret(&key, pid_a, &tampered, &nonce_a).is_err());
    }

    #[test]
    fn secret_hints_never_expose_tokens() {
        let discord = ChatopsSecret::new(
            "https://discord.com/api/webhooks/123456789012345678/superSecretTokenValue9876543210",
        );
        let d_hint = build_secret_hint(EgressProvider::Discord, &discord);
        assert_eq!(d_hint, "https://discord.com/api/webhooks/1234…/••••");
        assert!(!d_hint.contains("superSecretTokenValue"));
        assert!(!d_hint.contains("56789012345678"));

        let slack = ChatopsSecret::new(
            "https://hooks.slack.com/services/T01234567/B89ABCDEF/secretTokenValue1234567890",
        );
        let s_hint = build_secret_hint(EgressProvider::Slack, &slack);
        assert_eq!(s_hint, "https://hooks.slack.com/services/T01…/••••/••••");
        assert!(!s_hint.contains("secretTokenValue"));

        let tg = ChatopsSecret::new("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw");
        let t_hint = build_secret_hint(EgressProvider::Telegram, &tg);
        assert_eq!(t_hint, "Bot 123456789:••••");
        assert!(!t_hint.contains("AAHdqTcvCH"));
    }
}
