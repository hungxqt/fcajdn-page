//! Outbound ChatOps webhook settings (`settings.chatops`).

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine};
use serde::Deserialize;

use super::{wipe_bytes, Secret};

pub const CHATOPS_KEY_BYTES: usize = 32;

/// Development-only 32-byte placeholder key (64 hex chars). Never accept in production.
pub const DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER: &str =
    "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";

/// Test-only 32-byte placeholder key (64 hex chars). Never accept in production.
pub const TEST_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER: &str =
    "ffeeddccbbaa00998877665544332211ffeeddccbbaa00998877665544332211";

/// Structured error while decoding `CHATOPS_ENCRYPTION_KEY` without echoing key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatopsKeyParseError {
    Empty,
    InvalidFormat,
    WrongLength,
}

const fn default_max_endpoints() -> usize {
    20
}

const fn default_max_attempts() -> i16 {
    5
}

const fn default_retry_base_seconds() -> u64 {
    15
}

const fn default_retry_max_seconds() -> u64 {
    1800
}

const fn default_lease_seconds() -> u64 {
    30
}

const fn default_http_timeout_seconds() -> u64 {
    8
}

const fn default_connect_timeout_seconds() -> u64 {
    3
}

const fn default_min_endpoint_interval_ms() -> i64 {
    1000
}

const fn default_max_consecutive_permanent_failures() -> i16 {
    10
}

const fn default_sweep_batch_size() -> u64 {
    100
}

const fn default_requeue_after_seconds() -> u64 {
    60
}

const fn default_delivery_retention_days() -> u64 {
    60
}

const fn default_purge_batch_size() -> u64 {
    1000
}

/// Configuration for `P3-F03` organizer ChatOps webhook alerts (`settings.chatops`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ChatopsSettings {
    /// Feature flag. Defaults to `false` so existing environments boot until opted in.
    #[serde(default)]
    pub enabled: bool,
    /// 32-byte AES-256-GCM key (64 hex chars or 32-byte standard base64).
    #[serde(default)]
    pub encryption_key: Secret,
    /// Maximum configured ChatOps endpoints per installation (`1..=100`, default `20`).
    #[serde(default = "default_max_endpoints")]
    pub max_endpoints: usize,
    /// Maximum outbound HTTP attempts per delivery row (`1..=10`, default `5`).
    #[serde(default = "default_max_attempts")]
    pub max_attempts: i16,
    /// Base delay before the first retry in seconds (`5..=300`, default `15`).
    #[serde(default = "default_retry_base_seconds")]
    pub retry_base_seconds: u64,
    /// Maximum retry delay in seconds (`retry_base_seconds..=86400`, default `1800`).
    #[serde(default = "default_retry_max_seconds")]
    pub retry_max_seconds: u64,
    /// Worker DB lease duration in seconds (`10..=300`, default `30`).
    #[serde(default = "default_lease_seconds")]
    pub lease_seconds: u64,
    /// Total per-request HTTP timeout in seconds (`2..=30`, default `8`).
    #[serde(default = "default_http_timeout_seconds")]
    pub http_timeout_seconds: u64,
    /// TCP/TLS connect timeout in seconds (`1..=10`, default `3`).
    #[serde(default = "default_connect_timeout_seconds")]
    pub connect_timeout_seconds: u64,
    /// Minimum spacing between outbound sends to the same endpoint in milliseconds (`100..=60000`, default `1000`).
    #[serde(default = "default_min_endpoint_interval_ms")]
    pub min_endpoint_interval_ms: i64,
    /// Consecutive permanent failures before circuit-breaker pauses an endpoint (`3..=100`, default `10`).
    #[serde(default = "default_max_consecutive_permanent_failures")]
    pub max_consecutive_permanent_failures: i16,
    /// Maximum rows inspected per 1-minute `chatops_sweep` tick (`10..=1000`, default `100`).
    #[serde(default = "default_sweep_batch_size")]
    pub sweep_batch_size: u64,
    /// Minimum age since `last_enqueued_at` before `chatops_sweep` re-enqueues a pending row (`10..=3600`, default `60`).
    #[serde(default = "default_requeue_after_seconds")]
    pub requeue_after_seconds: u64,
    /// Retention period for finished (`sent`/`failed`) delivery logs in days (`7..=365`, default `60`).
    #[serde(default = "default_delivery_retention_days")]
    pub delivery_retention_days: u64,
    /// Bounded batch size for `purge_history` cleanup (`50..=10000`, default `1000`).
    #[serde(default = "default_purge_batch_size")]
    pub purge_batch_size: u64,
}

impl Default for ChatopsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            encryption_key: Secret::default(),
            max_endpoints: default_max_endpoints(),
            max_attempts: default_max_attempts(),
            retry_base_seconds: default_retry_base_seconds(),
            retry_max_seconds: default_retry_max_seconds(),
            lease_seconds: default_lease_seconds(),
            http_timeout_seconds: default_http_timeout_seconds(),
            connect_timeout_seconds: default_connect_timeout_seconds(),
            min_endpoint_interval_ms: default_min_endpoint_interval_ms(),
            max_consecutive_permanent_failures: default_max_consecutive_permanent_failures(),
            sweep_batch_size: default_sweep_batch_size(),
            requeue_after_seconds: default_requeue_after_seconds(),
            delivery_retention_days: default_delivery_retention_days(),
            purge_batch_size: default_purge_batch_size(),
        }
    }
}

/// Decode `CHATOPS_ENCRYPTION_KEY` raw material (either 64-char hex or 32-byte standard base64).
///
/// # Errors
/// Returns [`ChatopsKeyParseError`] without revealing secret bytes.
pub fn decode_chatops_key_raw(raw: &str) -> Result<[u8; CHATOPS_KEY_BYTES], ChatopsKeyParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ChatopsKeyParseError::Empty);
    }

    if trimmed.len() == CHATOPS_KEY_BYTES * 2 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut decoded = hex::decode(trimmed).map_err(|_| ChatopsKeyParseError::InvalidFormat)?;
        if decoded.len() != CHATOPS_KEY_BYTES {
            wipe_bytes(&mut decoded);
            return Err(ChatopsKeyParseError::WrongLength);
        }
        let mut out = [0u8; CHATOPS_KEY_BYTES];
        out.copy_from_slice(&decoded);
        wipe_bytes(&mut decoded);
        return Ok(out);
    }

    let mut decoded = BASE64_STANDARD
        .decode(trimmed)
        .map_err(|_| ChatopsKeyParseError::InvalidFormat)?;
    if decoded.len() != CHATOPS_KEY_BYTES {
        wipe_bytes(&mut decoded);
        return Err(ChatopsKeyParseError::WrongLength);
    }
    let mut out = [0u8; CHATOPS_KEY_BYTES];
    out.copy_from_slice(&decoded);
    wipe_bytes(&mut decoded);
    Ok(out)
}

impl ChatopsSettings {
    /// Decode `settings.chatops.encryption_key` into an exact 32-byte key.
    ///
    /// # Errors
    /// Returns a message naming `settings.chatops.encryption_key` without leaking key material.
    pub fn encryption_key_bytes(&self) -> Result<[u8; CHATOPS_KEY_BYTES], String> {
        decode_chatops_key_raw(self.encryption_key.expose()).map_err(|err| match err {
            ChatopsKeyParseError::Empty => {
                "settings.chatops.encryption_key must be configured before encrypting ChatOps secrets"
                    .to_string()
            }
            ChatopsKeyParseError::InvalidFormat | ChatopsKeyParseError::WrongLength => {
                "settings.chatops.encryption_key must be a 64-char hex or 32-byte base64 key"
                    .to_string()
            }
        })
    }

    /// Validate `settings.chatops` numeric bounds (and key syntax when non-empty).
    ///
    /// # Errors
    /// Returns a message naming `settings.chatops.<field>` when out of bounds.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=100).contains(&self.max_endpoints) {
            return Err("settings.chatops.max_endpoints must be between 1 and 100".to_string());
        }
        if !(1..=10).contains(&self.max_attempts) {
            return Err("settings.chatops.max_attempts must be between 1 and 10".to_string());
        }
        if !(5..=300).contains(&self.retry_base_seconds) {
            return Err(
                "settings.chatops.retry_base_seconds must be between 5 and 300".to_string(),
            );
        }
        if self.retry_max_seconds < self.retry_base_seconds || self.retry_max_seconds > 86_400 {
            return Err(
                "settings.chatops.retry_max_seconds must be between retry_base_seconds and 86400"
                    .to_string(),
            );
        }
        if !(10..=300).contains(&self.lease_seconds) {
            return Err("settings.chatops.lease_seconds must be between 10 and 300".to_string());
        }
        if !(2..=30).contains(&self.http_timeout_seconds) {
            return Err(
                "settings.chatops.http_timeout_seconds must be between 2 and 30".to_string(),
            );
        }
        if !(1..=10).contains(&self.connect_timeout_seconds)
            || self.connect_timeout_seconds > self.http_timeout_seconds
        {
            return Err(
                "settings.chatops.connect_timeout_seconds must be between 1 and min(10, http_timeout_seconds)"
                    .to_string(),
            );
        }
        if !(100..=60_000).contains(&self.min_endpoint_interval_ms) {
            return Err(
                "settings.chatops.min_endpoint_interval_ms must be between 100 and 60000"
                    .to_string(),
            );
        }
        if !(3..=100).contains(&self.max_consecutive_permanent_failures) {
            return Err(
                "settings.chatops.max_consecutive_permanent_failures must be between 3 and 100"
                    .to_string(),
            );
        }
        if !(10..=1000).contains(&self.sweep_batch_size) {
            return Err(
                "settings.chatops.sweep_batch_size must be between 10 and 1000".to_string(),
            );
        }
        if !(10..=3600).contains(&self.requeue_after_seconds) {
            return Err(
                "settings.chatops.requeue_after_seconds must be between 10 and 3600".to_string(),
            );
        }
        if !(7..=365).contains(&self.delivery_retention_days) {
            return Err(
                "settings.chatops.delivery_retention_days must be between 7 and 365".to_string(),
            );
        }
        if !(50..=10_000).contains(&self.purge_batch_size) {
            return Err(
                "settings.chatops.purge_batch_size must be between 50 and 10000".to_string(),
            );
        }
        if !self.encryption_key.expose().trim().is_empty() {
            let mut key = self.encryption_key_bytes()?;
            wipe_bytes(&mut key);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_disabled_by_default() {
        let s = ChatopsSettings::default();
        assert!(!s.enabled);
        assert!(s.validate().is_ok());
        assert_eq!(
            s.encryption_key_bytes(),
            Err(
                "settings.chatops.encryption_key must be configured before encrypting ChatOps secrets"
                    .to_string()
            )
        );
    }

    #[test]
    fn supports_64_hex_and_32_byte_base64_keys() {
        let mut s = ChatopsSettings {
            encryption_key: Secret::new(DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER),
            ..Default::default()
        };
        let hex_key = s.encryption_key_bytes().expect("64-hex key should decode");
        assert_eq!(hex_key[0], 0x11);
        assert_eq!(hex_key[31], 0xff);

        s.encryption_key = Secret::new(BASE64_STANDARD.encode(hex_key));
        let b64_key = s.encryption_key_bytes().expect("base64 key should decode");
        assert_eq!(b64_key, hex_key);

        s.encryption_key = Secret::new("short-key");
        let err = s.encryption_key_bytes().unwrap_err();
        assert!(err.contains("settings.chatops.encryption_key"), "{err}");
        assert!(!err.contains("short-key"), "{err}");
    }
}
