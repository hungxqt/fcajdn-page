//! One-time auth tokens (email verification, password reset), design 7.5.
//!
//! The raw token exists only in the worker's memory and in the email. The database stores the
//! SHA-256 hex digest. The raw value has no `Display`/`Serialize` and a masked `Debug`, so it
//! cannot reach a log line or a job payload by accident.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, TryRngCore};
use sha2::{Digest, Sha256};

pub struct RawToken(String);

impl RawToken {
    /// The raw token text. Use only to build the email link.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for RawToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RawToken(***)")
    }
}

/// 32 bytes from the OS CSPRNG, base64url without padding (43 characters), plus its SHA-256 hex.
///
/// # Panics
/// Panics when the operating system cannot provide randomness. Continuing would mean issuing a
/// predictable token, so there is no fallback.
#[must_use]
pub fn generate() -> (RawToken, String) {
    let mut bytes = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .expect("operating system random number generator is unavailable");
    let raw = URL_SAFE_NO_PAD.encode(bytes);
    let digest = hash(&raw);
    (RawToken(raw), digest)
}

/// Lowercase hex SHA-256 of the raw token.
#[must_use]
pub fn hash(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_43_url_safe_chars_and_matching_hash() {
        let (raw, digest) = generate();
        assert_eq!(raw.expose().len(), 43);
        assert!(raw
            .expose()
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(digest.len(), 64);
        assert_eq!(digest, hash(raw.expose()));
    }

    #[test]
    fn tokens_are_unique() {
        assert_ne!(generate().0.expose(), generate().0.expose());
    }

    #[test]
    fn hash_is_sha256_hex() {
        // sha256("abc")
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn debug_never_prints_the_token() {
        let (raw, _) = generate();
        let shown = format!("{raw:?}");
        assert_eq!(shown, "RawToken(***)");
        assert!(!shown.contains(raw.expose()));
    }
}
