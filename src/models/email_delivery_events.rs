//! Append-only zero-PII email delivery telemetry log (`email_delivery_events`, Wave 4 Finding 24).
//!
//! Stores only `email_sha256` (`CHAR(64)`), never raw email addresses, and deduplicates by
//! `provider_event_id` (`ON CONFLICT DO NOTHING RETURNING id`) so duplicate webhook deliveries
//! never re-suppress an address that an Admin already lifted.

use chrono::{DateTime, FixedOffset, Utc};
use sea_orm::{
    prelude::*, ConnectionTrait, DatabaseBackend, DatabaseTransaction, Statement, Value,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::errors::AppError;

pub use super::_entities::email_delivery_events::{ActiveModel, Column, Entity, Model};
pub type EmailDeliveryEvents = Entity;

pub const DIAGNOSTIC_MAX_CHARS: usize = 128;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, _insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryEventType {
    HardBounce,
    SoftBounce,
    Complaint,
}

impl DeliveryEventType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HardBounce => "hard_bounce",
            Self::SoftBounce => "soft_bounce",
            Self::Complaint => "complaint",
        }
    }
}

/// Compute lowercase hex SHA-256 of a normalized email address for zero-PII event telemetry.
#[must_use]
pub fn email_sha256_hex(email_normalized: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(email_normalized.as_bytes());
    hex::encode(hasher.finalize())
}

/// Sanitize SMTP / provider diagnostic strings before DB persistence:
/// 1. Replace CR/LF/control chars with spaces (`ck_email_delivery_events_diagnostic` forbids CR/LF).
/// 2. Redact any token containing `'@'` to `<redacted>` so zero recipient PII leaks into diagnostics.
/// 3. Truncate cleanly to `DIAGNOSTIC_MAX_CHARS` (128 Unicode scalars).
#[must_use]
pub fn sanitize_diagnostic_code(raw: &str) -> Option<String> {
    let cleaned_chars: String = raw
        .chars()
        .map(|c| {
            if c == '\0' || c == '\r' || c == '\n' || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();

    let mut tokens = Vec::new();
    for part in cleaned_chars.split_whitespace() {
        if part.contains('@') {
            tokens.push("<redacted>");
        } else {
            tokens.push(part);
        }
    }
    let joined = tokens.join(" ");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(DIAGNOSTIC_MAX_CHARS).collect();
    let final_trimmed = truncated.trim();
    if final_trimmed.is_empty() {
        None
    } else {
        Some(final_trimmed.to_string())
    }
}

/// Generate candidate `Message-ID` forms (with and without surrounding `<...>`) to match
/// `email_notifications.message_id` via `ix_email_notifications_message_id`.
#[must_use]
pub fn message_id_candidates(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return Vec::new();
    }
    let inner = trimmed
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(trimmed)
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    let bracketed = format!("<{inner}>");
    if bracketed == inner {
        vec![bracketed]
    } else {
        vec![trimmed.to_string(), bracketed, inner.to_string()]
            .into_iter()
            .fold(Vec::new(), |mut acc, item| {
                if !item.is_empty() && item.len() <= 255 && !acc.contains(&item) {
                    acc.push(item);
                }
                acc
            })
    }
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

impl Model {
    /// Insert an `email_delivery_events` row only if `provider_event_id` has never been seen before.
    /// Returns `Ok(Some(inserted_id))` when newly inserted, or `Ok(None)` when duplicate.
    ///
    /// # Errors
    /// Propagates any database error or invalid `provider_event_id`.
    pub async fn insert_event_if_new_in_tx(
        tx: &DatabaseTransaction,
        provider_event_id: &str,
        event_type: DeliveryEventType,
        email_normalized: &str,
        email_notification_id: Option<i64>,
        diagnostic_code: Option<&str>,
        occurred_at: Option<DateTime<FixedOffset>>,
    ) -> Result<Option<i64>, AppError> {
        let trimmed_id: String = provider_event_id
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .chars()
            .take(128)
            .collect();
        if trimmed_id.is_empty() {
            return Err(AppError::validation(
                "provider_event_id",
                "invalid_provider_event_id",
                "provider_event_id must be a non-empty string.",
            ));
        }
        let pid = Uuid::new_v4();
        let sha = email_sha256_hex(email_normalized);
        let occurred = occurred_at.unwrap_or_else(|| Utc::now().fixed_offset());
        let row = tx
            .query_one_raw(stmt(
                r"INSERT INTO email_delivery_events
       (pid, provider_event_id, event_type, email_sha256, email_notification_id, diagnostic_code, occurred_at, created_at)
VALUES ($1::uuid, $2::varchar, $3::varchar, $4::char(64), $5::bigint, $6::varchar, $7::timestamptz, now())
ON CONFLICT (provider_event_id) DO NOTHING
RETURNING id",
                vec![
                    pid.into(),
                    trimmed_id.into(),
                    event_type.as_str().into(),
                    sha.into(),
                    email_notification_id.into(),
                    diagnostic_code.map(str::to_string).into(),
                    occurred.into(),
                ],
            ))
            .await?;
        Ok(match row {
            Some(r) => Some(r.try_get::<i64>("", "id")?),
            None => None,
        })
    }

    /// Count `hard_bounce` and `complaint` delivery events over the rolling 24-hour window (`created_at > now() - interval '24 hours'`).
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn count_24h_by_type<C: ConnectionTrait>(db: &C) -> Result<(i64, i64), DbErr> {
        let row = db
            .query_one_raw(stmt(
                r"SELECT
    COALESCE(COUNT(*) FILTER (WHERE event_type = 'hard_bounce'), 0)::bigint AS hard_bounces_24h,
    COALESCE(COUNT(*) FILTER (WHERE event_type = 'complaint'), 0)::bigint AS complaints_24h
  FROM email_delivery_events
 WHERE created_at > now() - interval '24 hours'",
                Vec::new(),
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("email_delivery_events:count_24h_no_row".into()))?;
        Ok((
            row.try_get("", "hard_bounces_24h")?,
            row.try_get("", "complaints_24h")?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_diagnostic_redacts_emails_strips_newlines_and_caps_at_128() {
        let dirty = "550 5.1.1 <victim.User@Example.Com>:\r\n User unknown\nplease contact admin@other.test";
        let sanitized = sanitize_diagnostic_code(dirty).unwrap();
        assert!(!sanitized.contains('@'));
        assert!(!sanitized.contains("victim"));
        assert!(!sanitized.contains('\r'));
        assert!(!sanitized.contains('\n'));
        assert!(sanitized.contains("<redacted>"));

        let long = "x".repeat(200);
        assert_eq!(
            sanitize_diagnostic_code(&long).unwrap().chars().count(),
            128
        );
        assert_eq!(sanitize_diagnostic_code("  \r\n\t "), None);
    }

    #[test]
    fn message_id_candidates_normalize_brackets() {
        assert_eq!(
            message_id_candidates(" <abc-123@example.org> "),
            vec![
                "<abc-123@example.org>".to_string(),
                "abc-123@example.org".to_string()
            ]
        );
        assert_eq!(
            message_id_candidates("abc-123@example.org"),
            vec![
                "abc-123@example.org".to_string(),
                "<abc-123@example.org>".to_string()
            ]
        );
        assert!(message_id_candidates("  ").is_empty());
    }
}
