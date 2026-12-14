//! Domain-separated HMAC-SHA256 action tokens for anti-scanner RSVP reconfirmation links
//! (`P1-F04`).
//!
//! Tokens derive a dedicated 32-byte subkey from `settings.notifications.unsubscribe_token_secret`
//! using context `b"fcaj-rsvp-reconfirm-v1:subkey"` so unsubscribe tokens can never be replayed
//! against reconfirmation endpoints (and vice versa).
//!
//! Format: `base64url("v1:" event_pid ":" participation_pid ":" schedule_revision ":" exp_unix) "." base64url(HMAC-SHA256(subkey, payload))`.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::errors::AppError;

type HmacSha256 = Hmac<Sha256>;

/// Context string separating RSVP reconfirmation signing keys from unsubscribe & rate-limit keys.
pub const SUBKEY_DERIVATION_CONTEXT: &[u8] = b"fcaj-rsvp-reconfirm-v1:subkey";

/// Maximum accepted token string length (protects endpoint from oversized allocations/work).
pub const MAX_TOKEN_LEN: usize = 512;

/// Maximum token lifetime in seconds from issuance (14 days, further bounded by `event.starts_at`).
pub const MAX_TOKEN_TTL_SECONDS: i64 = 14 * 86_400;

const TOKEN_VERSION: &str = "v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsvpTokenClaims {
    pub event_pid: Uuid,
    pub participation_pid: Uuid,
    pub schedule_revision: i32,
    pub exp_unix: i64,
}

fn derive_subkey(secret: &str) -> [u8; 32] {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts arbitrary key lengths");
    mac.update(SUBKEY_DERIVATION_CONTEXT);
    mac.finalize().into_bytes().into()
}

fn mac_for_subkey(subkey: &[u8; 32]) -> HmacSha256 {
    HmacSha256::new_from_slice(subkey).expect("HMAC accepts 32-byte keys")
}

/// Compute safe expiration Unix timestamp bounded by `min(starts_at, now + 14 days)`.
#[must_use]
pub fn bounded_expiration_unix(starts_at_unix: i64, now_unix: i64) -> i64 {
    starts_at_unix.min(now_unix.saturating_add(MAX_TOKEN_TTL_SECONDS))
}

/// Issue a URL-safe HMAC-SHA256 RSVP reconfirmation token.
#[must_use]
pub fn issue(
    secret: &str,
    event_pid: Uuid,
    participation_pid: Uuid,
    schedule_revision: i32,
    exp_unix: i64,
) -> String {
    let subkey = derive_subkey(secret);
    let payload =
        format!("{TOKEN_VERSION}:{event_pid}:{participation_pid}:{schedule_revision}:{exp_unix}");
    let mut m = mac_for_subkey(&subkey);
    m.update(payload.as_bytes());
    let tag = m.finalize().into_bytes();
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(payload.as_bytes()),
        URL_SAFE_NO_PAD.encode(tag)
    )
}

/// Verify `token` in constant time against the domain-separated subkey and check `now_unix <= exp_unix`.
///
/// # Errors
/// Returns uniform [`AppError::InvalidToken`] for oversized, malformed, tampered, foreign-secret,
/// cross-domain, or expired tokens.
pub fn verify(secret: &str, token: &str, now_unix: i64) -> Result<RsvpTokenClaims, AppError> {
    if token.is_empty() || token.len() > MAX_TOKEN_LEN {
        return Err(AppError::InvalidToken);
    }
    let (payload_b64, tag_b64) = token.split_once('.').ok_or(AppError::InvalidToken)?;
    if payload_b64.is_empty() || tag_b64.is_empty() || tag_b64.contains('.') {
        return Err(AppError::InvalidToken);
    }
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| AppError::InvalidToken)?;
    let tag = URL_SAFE_NO_PAD
        .decode(tag_b64)
        .map_err(|_| AppError::InvalidToken)?;

    let subkey = derive_subkey(secret);
    let mut m = mac_for_subkey(&subkey);
    m.update(&payload);
    m.verify_slice(&tag).map_err(|_| AppError::InvalidToken)?;

    let payload_str = std::str::from_utf8(&payload).map_err(|_| AppError::InvalidToken)?;
    let mut parts = payload_str.split(':');
    let version = parts.next().ok_or(AppError::InvalidToken)?;
    let event_str = parts.next().ok_or(AppError::InvalidToken)?;
    let part_str = parts.next().ok_or(AppError::InvalidToken)?;
    let rev_str = parts.next().ok_or(AppError::InvalidToken)?;
    let exp_str = parts.next().ok_or(AppError::InvalidToken)?;
    if parts.next().is_some() || version != TOKEN_VERSION {
        return Err(AppError::InvalidToken);
    }

    let event_pid = Uuid::parse_str(event_str).map_err(|_| AppError::InvalidToken)?;
    let participation_pid = Uuid::parse_str(part_str).map_err(|_| AppError::InvalidToken)?;
    let schedule_revision = rev_str.parse::<i32>().map_err(|_| AppError::InvalidToken)?;
    if schedule_revision < 0 {
        return Err(AppError::InvalidToken);
    }
    let exp_unix = exp_str.parse::<i64>().map_err(|_| AppError::InvalidToken)?;
    if now_unix > exp_unix {
        return Err(AppError::InvalidToken);
    }

    Ok(RsvpTokenClaims {
        event_pid,
        participation_pid,
        schedule_revision,
        exp_unix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::unsubscribe_tokens;

    const SECRET: &str = "unit-test-rsvp-secret-0123456789abcd";

    fn sample_pids() -> (Uuid, Uuid) {
        (
            Uuid::parse_str("3f2b8c1e-9a4d-4e57-8f0a-1b2c3d4e5f60").unwrap(),
            Uuid::parse_str("7a1c5e90-1234-4b89-9abc-def012345678").unwrap(),
        )
    }

    #[test]
    fn round_trip_and_claims() {
        let (event_pid, participation_pid) = sample_pids();
        let now = 1_800_000_000_i64;
        let exp = now + 3_600;
        let token = issue(SECRET, event_pid, participation_pid, 2, exp);
        let claims = verify(SECRET, &token, now).expect("valid token must verify");
        assert_eq!(
            claims,
            RsvpTokenClaims {
                event_pid,
                participation_pid,
                schedule_revision: 2,
                exp_unix: exp,
            }
        );
        // Exact boundary `now == exp` still verifies.
        assert!(verify(SECRET, &token, exp).is_ok());
    }

    #[test]
    fn token_is_url_safe_and_has_two_parts() {
        let (event_pid, participation_pid) = sample_pids();
        let token = issue(SECRET, event_pid, participation_pid, 0, 1_800_003_600);
        assert_eq!(token.matches('.').count(), 1);
        assert!(token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
        assert!(!token.contains('='));
        assert!(token.len() <= MAX_TOKEN_LEN);
    }

    #[test]
    fn rejects_tampered_payload_or_tag() {
        let (event_pid, participation_pid) = sample_pids();
        let now = 1_800_000_000_i64;
        let token = issue(SECRET, event_pid, participation_pid, 1, now + 3_600);
        let (p_b64, t_b64) = token.split_once('.').unwrap();

        let mut payload_bytes = p_b64.as_bytes().to_vec();
        payload_bytes[0] = if payload_bytes[0] == b'a' { b'b' } else { b'a' };
        let tampered_payload = format!("{}.{}", String::from_utf8(payload_bytes).unwrap(), t_b64);
        assert!(matches!(
            verify(SECRET, &tampered_payload, now),
            Err(AppError::InvalidToken)
        ));

        let mut tag_bytes = t_b64.as_bytes().to_vec();
        let last = tag_bytes.len() - 1;
        tag_bytes[last] = if tag_bytes[last] == b'a' { b'b' } else { b'a' };
        let tampered_tag = format!("{}.{}", p_b64, String::from_utf8(tag_bytes).unwrap());
        assert!(matches!(
            verify(SECRET, &tampered_tag, now),
            Err(AppError::InvalidToken)
        ));

        let extra_segment = format!("{token}.extra");
        assert!(matches!(
            verify(SECRET, &extra_segment, now),
            Err(AppError::InvalidToken)
        ));
    }

    #[test]
    fn rejects_wrong_secret_and_cross_domain_unsubscribe_token() {
        let (event_pid, participation_pid) = sample_pids();
        let now = 1_800_000_000_i64;
        let token = issue(SECRET, event_pid, participation_pid, 0, now + 3_600);
        assert!(matches!(
            verify("different-secret-0123456789abcdef", &token, now),
            Err(AppError::InvalidToken)
        ));

        let unsub_token = unsubscribe_tokens::issue(SECRET, participation_pid, "event_published");
        assert!(matches!(
            verify(SECRET, &unsub_token, now),
            Err(AppError::InvalidToken)
        ));
        assert!(matches!(
            unsubscribe_tokens::verify(SECRET, &token),
            Err(AppError::InvalidToken)
        ));
    }

    #[test]
    fn rejects_expired_and_overlong_tokens() {
        let (event_pid, participation_pid) = sample_pids();
        let now = 1_800_000_000_i64;
        let token = issue(SECRET, event_pid, participation_pid, 0, now + 60);
        assert!(matches!(
            verify(SECRET, &token, now + 61),
            Err(AppError::InvalidToken)
        ));
        let overlong = "a".repeat(MAX_TOKEN_LEN + 1);
        assert!(matches!(
            verify(SECRET, &overlong, now),
            Err(AppError::InvalidToken)
        ));
        assert!(matches!(
            verify(SECRET, "", now),
            Err(AppError::InvalidToken)
        ));
    }

    #[test]
    fn bounded_expiration_caps_at_14_days_or_event_start() {
        let now = 1_800_000_000_i64;
        assert_eq!(bounded_expiration_unix(now + 3600, now), now + 3600);
        assert_eq!(
            bounded_expiration_unix(now + 30 * 86_400, now),
            now + MAX_TOKEN_TTL_SECONDS
        );
    }
}
