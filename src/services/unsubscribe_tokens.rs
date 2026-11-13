//! Unsubscribe tokens (design 10.6). Stateless and non-expiring (an unsubscribe link must keep
//! working); rotating `settings.notifications.unsubscribe_token_secret` revokes them all.
//!
//! Format: `base64url(user_pid ":" notification_type) "." base64url(HMAC-SHA256(secret, payload))`,
//! both parts without padding. The MAC is checked in constant time before the payload is parsed.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::errors::AppError;

type HmacSha256 = Hmac<Sha256>;

/// Longest token accepted. A real token is about 110 characters; this only bounds the work an
/// attacker can make the endpoint do.
const MAX_TOKEN_LEN: usize = 512;

fn mac(secret: &str) -> HmacSha256 {
    // HMAC accepts keys of any length, so this cannot fail.
    HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length")
}

/// Build the token for `user_pid` and `notification_type`.
#[must_use]
pub fn issue(secret: &str, user_pid: Uuid, notification_type: &str) -> String {
    let payload = format!("{user_pid}:{notification_type}");
    let mut m = mac(secret);
    m.update(payload.as_bytes());
    let tag = m.finalize().into_bytes();
    format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(payload.as_bytes()),
        URL_SAFE_NO_PAD.encode(tag)
    )
}

/// Verify `token` and return `(user_pid, notification_type)`. The type is returned as written in
/// the (authentic) payload; the caller checks it against the catalogue.
///
/// # Errors
/// `AppError::InvalidToken` for any malformed, tampered or foreign-secret token. All failures
/// look the same to the caller.
pub fn verify(secret: &str, token: &str) -> Result<(Uuid, String), AppError> {
    if token.len() > MAX_TOKEN_LEN {
        return Err(AppError::InvalidToken);
    }
    let (payload_b64, tag_b64) = token.split_once('.').ok_or(AppError::InvalidToken)?;
    if tag_b64.contains('.') {
        return Err(AppError::InvalidToken);
    }
    let payload = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| AppError::InvalidToken)?;
    let tag = URL_SAFE_NO_PAD
        .decode(tag_b64)
        .map_err(|_| AppError::InvalidToken)?;

    let mut m = mac(secret);
    m.update(&payload);
    m.verify_slice(&tag).map_err(|_| AppError::InvalidToken)?;

    let payload = String::from_utf8(payload).map_err(|_| AppError::InvalidToken)?;
    let (pid, notification_type) = payload.split_once(':').ok_or(AppError::InvalidToken)?;
    let pid = Uuid::parse_str(pid).map_err(|_| AppError::InvalidToken)?;
    if notification_type.is_empty() || notification_type.contains(':') {
        return Err(AppError::InvalidToken);
    }
    Ok((pid, notification_type.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "unit-test-secret-0123456789";

    fn pid() -> Uuid {
        Uuid::parse_str("3f2b8c1e-9a4d-4e57-8f0a-1b2c3d4e5f60").unwrap()
    }

    #[test]
    fn round_trip() {
        let token = issue(SECRET, pid(), "event_published");
        let (p, t) = verify(SECRET, &token).unwrap();
        assert_eq!(p, pid());
        assert_eq!(t, "event_published");
    }

    #[test]
    fn token_is_url_safe_and_has_two_parts() {
        let token = issue(SECRET, pid(), "event_published");
        assert_eq!(token.matches('.').count(), 1);
        assert!(token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
        assert!(!token.contains('='));
    }

    #[test]
    fn deterministic_for_the_same_input() {
        assert_eq!(
            issue(SECRET, pid(), "event_published"),
            issue(SECRET, pid(), "event_published")
        );
        assert_ne!(
            issue(SECRET, pid(), "event_published"),
            issue(SECRET, Uuid::nil(), "event_published")
        );
    }

    #[test]
    fn wrong_secret_is_rejected() {
        let token = issue(SECRET, pid(), "event_published");
        assert!(matches!(
            verify("another-secret-0123456789", &token),
            Err(AppError::InvalidToken)
        ));
        assert!(matches!(verify("", &token), Err(AppError::InvalidToken)));
    }

    #[test]
    fn tampered_payload_is_rejected() {
        let token = issue(SECRET, pid(), "event_published");
        let (_, tag) = token.split_once('.').unwrap();
        // A different (validly encoded) payload with the old tag.
        let forged_payload = URL_SAFE_NO_PAD.encode(format!("{}:event_published", Uuid::nil()));
        assert!(matches!(
            verify(SECRET, &format!("{forged_payload}.{tag}")),
            Err(AppError::InvalidToken)
        ));
        // A different type with the old tag.
        let other_type = URL_SAFE_NO_PAD.encode(format!("{}:newsletter", pid()));
        assert!(matches!(
            verify(SECRET, &format!("{other_type}.{tag}")),
            Err(AppError::InvalidToken)
        ));
    }

    #[test]
    fn tampered_tag_is_rejected() {
        let token = issue(SECRET, pid(), "event_published");
        let (payload, tag) = token.split_once('.').unwrap();
        let mut bytes = URL_SAFE_NO_PAD.decode(tag).unwrap();
        bytes[0] ^= 1;
        let bad = format!("{payload}.{}", URL_SAFE_NO_PAD.encode(&bytes));
        assert!(matches!(verify(SECRET, &bad), Err(AppError::InvalidToken)));
        // Truncated and extended tags.
        let short = format!("{payload}.{}", URL_SAFE_NO_PAD.encode(&bytes[..16]));
        assert!(matches!(
            verify(SECRET, &short),
            Err(AppError::InvalidToken)
        ));
        let mut long = URL_SAFE_NO_PAD.decode(tag).unwrap();
        long.push(0);
        let long = format!("{payload}.{}", URL_SAFE_NO_PAD.encode(&long));
        assert!(matches!(verify(SECRET, &long), Err(AppError::InvalidToken)));
    }

    #[test]
    fn malformed_input_is_rejected() {
        let valid = issue(SECRET, pid(), "event_published");
        let (payload, tag) = valid.split_once('.').unwrap();
        for bad in [
            "",
            ".",
            "abc",
            "no-dot-here",
            &format!("{payload}."),
            &format!(".{tag}"),
            &format!("{payload}.{tag}.extra"),
            &format!("{payload}={tag}"),
            "!!!.???",
            &format!("{payload}.{tag}\n"),
            &format!(" {payload}.{tag}"),
            &"a".repeat(MAX_TOKEN_LEN + 1),
        ] {
            assert!(
                matches!(verify(SECRET, bad), Err(AppError::InvalidToken)),
                "should reject {bad:?}"
            );
        }
    }

    #[test]
    fn authentic_but_malformed_payloads_are_rejected() {
        // Correctly signed, but the payload is not `<uuid>:<type>`.
        let sign = |payload: &str| {
            let mut m = mac(SECRET);
            m.update(payload.as_bytes());
            format!(
                "{}.{}",
                URL_SAFE_NO_PAD.encode(payload.as_bytes()),
                URL_SAFE_NO_PAD.encode(m.finalize().into_bytes())
            )
        };
        for payload in [
            "no-colon",
            "not-a-uuid:event_published",
            &format!("{}:", pid()),
            &format!("{}:event:published", pid()),
            &format!("{}:event_published:", pid()),
        ] {
            assert!(
                matches!(verify(SECRET, &sign(payload)), Err(AppError::InvalidToken)),
                "should reject payload {payload:?}"
            );
        }
        // Control: a well-formed payload signed the same way is accepted.
        assert!(verify(SECRET, &sign(&format!("{}:event_published", pid()))).is_ok());
    }
}
