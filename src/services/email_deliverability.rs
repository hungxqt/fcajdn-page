//! Bounce & complaint suppression pipeline (`API-122..124`, Wave 4 Finding 24).
//!
//! - Zero-SSRF webhook verification via constant-time HMAC-SHA256 (`t=<unix>,v1=<hex>`)
//!   over `<unix_ts>.<raw_body>` with configurable replay window before JSON parsing.
//! - Supports both canonical JSON events and Amazon SES / SNS Bounce/Complaint envelopes
//!   without ever performing outbound HTTP calls.
//! - Synchronous `SMTP 5xx` capture strictly for `"smtp_permanent"` and `"invalid_address"`.

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use hmac::{Hmac, Mac};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseConnection, EntityTrait, QueryFilter,
    Statement, Value,
};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        email_delivery_events::{
            self, message_id_candidates, sanitize_diagnostic_code, DeliveryEventType,
        },
        email_suppressions::{
            self, normalize_email, SuppressionFilter, SuppressionReason, SuppressionSource,
            SuppressionStatusFilter, LIFT_REASON_MAX, LIFT_REASON_MIN, SEARCH_QUERY_MAX,
        },
    },
    services::{
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::email_suppressions::{
        EmailSuppressionListResponse, EmailSuppressionSummaryView, EmailSuppressionView,
        WebhookIngestResultView,
    },
};

type HmacSha256 = Hmac<Sha256>;

pub const MAX_WEBHOOK_BODY_BYTES: usize = 262_144;
pub const MAX_WEBHOOK_EVENTS_PER_BATCH: usize = 100;
pub const WEBHOOK_SIGNATURE_HEADER: &str = "x-webhook-signature";

/// Sign `<unix_ts>.<raw_body>` using `t=<unix_ts>,v1=<hex_mac>` (used by tests & CLI docs).
///
/// # Panics
/// Never panics (`Hmac<Sha256>` accepts keys of any length).
#[must_use]
pub fn sign_webhook_payload(secret: &str, unix_ts: i64, raw_body: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .expect("HMAC-SHA256 accepts keys of any length");
    mac.update(unix_ts.to_string().as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    let hex_sig = hex::encode(mac.finalize().into_bytes());
    format!("t={unix_ts},v1={hex_sig}")
}

/// Verify constant-time `t=<unix_ts>,v1=<hex_mac>` over raw bytes before JSON parsing.
///
/// # Errors
/// Returns [`AppError::InvalidWebhookSignature`] (`401`) on missing/expired/invalid signatures.
pub fn verify_webhook_signature(
    secret: &str,
    signature_header: Option<&str>,
    raw_body: &[u8],
    now_unix: i64,
    replay_window_secs: i64,
) -> Result<(), AppError> {
    if secret.trim().is_empty() {
        return Err(AppError::InvalidWebhookSignature);
    }
    let header_str = signature_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(AppError::InvalidWebhookSignature)?;

    let mut ts_opt: Option<i64> = None;
    let mut v1_opt: Option<&str> = None;
    for part in header_str.split(',') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("t=") {
            ts_opt = val.trim().parse::<i64>().ok();
        } else if let Some(val) = trimmed.strip_prefix("v1=") {
            v1_opt = Some(val.trim());
        }
    }

    let ts = ts_opt.ok_or(AppError::InvalidWebhookSignature)?;
    let sig_hex = v1_opt.ok_or(AppError::InvalidWebhookSignature)?;
    if (now_unix - ts).abs() > replay_window_secs {
        return Err(AppError::InvalidWebhookSignature);
    }

    let sig_bytes = hex::decode(sig_hex).map_err(|_| AppError::InvalidWebhookSignature)?;
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| AppError::InvalidWebhookSignature)?;
    mac.update(ts.to_string().as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    mac.verify_slice(&sig_bytes)
        .map_err(|_| AppError::InvalidWebhookSignature)
}

#[derive(Debug, Clone)]
pub struct NormalizedWebhookEvent {
    pub provider_event_id: String,
    pub event_type: DeliveryEventType,
    pub email_normalized: String,
    pub message_id: Option<String>,
    pub diagnostic_code: Option<String>,
    pub occurred_at: Option<DateTime<FixedOffset>>,
}

#[derive(Debug, Deserialize)]
struct CanonicalEventInput {
    provider_event_id: String,
    event_type: String,
    email: String,
    message_id: Option<String>,
    diagnostic_code: Option<String>,
    occurred_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CanonicalBatchInput {
    events: Vec<CanonicalEventInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesBounceRecipient {
    email_address: String,
    diagnostic_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesBouncePayload {
    bounce_type: Option<String>,
    bounced_recipients: Option<Vec<SesBounceRecipient>>,
    timestamp: Option<String>,
    feedback_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesComplaintRecipient {
    email_address: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesComplaintPayload {
    complained_recipients: Option<Vec<SesComplaintRecipient>>,
    timestamp: Option<String>,
    feedback_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesMailHeader {
    message_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SesEventEnvelope {
    event_type: Option<String>,
    notification_type: Option<String>,
    mail: Option<SesMailHeader>,
    bounce: Option<SesBouncePayload>,
    complaint: Option<SesComplaintPayload>,
}

fn parse_rfc3339_opt(raw: Option<&str>) -> Option<DateTime<FixedOffset>> {
    raw.and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
}

fn normalize_canonical(ev: CanonicalEventInput) -> Result<NormalizedWebhookEvent, AppError> {
    let provider_event_id = ev.provider_event_id.trim().to_string();
    if provider_event_id.is_empty() || provider_event_id.len() > 128 {
        return Err(AppError::validation(
            "provider_event_id",
            "invalid_provider_event_id",
            "provider_event_id must be 1..=128 characters.",
        ));
    }
    let event_type = match ev.event_type.trim() {
        "hard_bounce" => DeliveryEventType::HardBounce,
        "soft_bounce" => DeliveryEventType::SoftBounce,
        "complaint" => DeliveryEventType::Complaint,
        _ => {
            return Err(AppError::validation(
                "event_type",
                "invalid_event_type",
                "event_type must be hard_bounce, soft_bounce, or complaint.",
            ));
        }
    };
    let email_normalized = normalize_email(&ev.email);
    if email_normalized.len() < 3 || email_normalized.len() > 320 || !email_normalized.contains('@')
    {
        return Err(AppError::validation(
            "email",
            "invalid_email",
            "Invalid recipient email address in webhook event.",
        ));
    }
    Ok(NormalizedWebhookEvent {
        provider_event_id,
        event_type,
        email_normalized,
        message_id: ev
            .message_id
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty()),
        diagnostic_code: ev
            .diagnostic_code
            .as_deref()
            .and_then(sanitize_diagnostic_code),
        occurred_at: parse_rfc3339_opt(ev.occurred_at.as_deref()),
    })
}

fn parse_ses_envelope(val: serde_json::Value) -> Result<Vec<NormalizedWebhookEvent>, AppError> {
    let env: SesEventEnvelope = serde_json::from_value(val).map_err(|_| {
        AppError::validation(
            "payload",
            "invalid_payload",
            "Malformed SES/SNS notification payload.",
        )
    })?;
    let kind = env
        .event_type
        .as_deref()
        .or(env.notification_type.as_deref())
        .unwrap_or("");
    let message_id = env
        .mail
        .and_then(|m| m.message_id)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    if kind.eq_ignore_ascii_case("Bounce") {
        let bounce = env.bounce.ok_or_else(|| {
            AppError::validation("payload", "invalid_payload", "Missing SES bounce details.")
        })?;
        let ev_type = match bounce.bounce_type.as_deref() {
            Some(t) if t.eq_ignore_ascii_case("Transient") => DeliveryEventType::SoftBounce,
            _ => DeliveryEventType::HardBounce,
        };
        let feedback_id = bounce
            .feedback_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let occurred_at = parse_rfc3339_opt(bounce.timestamp.as_deref());
        for (idx, rec) in bounce
            .bounced_recipients
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let email = normalize_email(&rec.email_address);
            if email.len() < 3 || !email.contains('@') {
                continue;
            }
            out.push(NormalizedWebhookEvent {
                provider_event_id: format!("ses:{feedback_id}:{idx}"),
                event_type: ev_type,
                email_normalized: email,
                message_id: message_id.clone(),
                diagnostic_code: rec
                    .diagnostic_code
                    .as_deref()
                    .and_then(sanitize_diagnostic_code),
                occurred_at,
            });
        }
    } else if kind.eq_ignore_ascii_case("Complaint") {
        let complaint = env.complaint.ok_or_else(|| {
            AppError::validation(
                "payload",
                "invalid_payload",
                "Missing SES complaint details.",
            )
        })?;
        let feedback_id = complaint
            .feedback_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let occurred_at = parse_rfc3339_opt(complaint.timestamp.as_deref());
        for (idx, rec) in complaint
            .complained_recipients
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let email = normalize_email(&rec.email_address);
            if email.len() < 3 || !email.contains('@') {
                continue;
            }
            out.push(NormalizedWebhookEvent {
                provider_event_id: format!("ses:{feedback_id}:{idx}"),
                event_type: DeliveryEventType::Complaint,
                email_normalized: email,
                message_id: message_id.clone(),
                diagnostic_code: None,
                occurred_at,
            });
        }
    }
    Ok(out)
}

/// Parse webhook JSON after HMAC verification. Zero outbound network fetches (never fetches
/// SNS `SubscribeURL` or `SigningCertURL`).
///
/// # Errors
/// Returns `400 validation_failed` for invalid JSON structures or batch > 100 items.
pub fn parse_webhook_events(raw_body: &[u8]) -> Result<Vec<NormalizedWebhookEvent>, AppError> {
    let val: serde_json::Value = serde_json::from_slice(raw_body).map_err(|_| {
        AppError::validation(
            "payload",
            "invalid_json",
            "Webhook request body must be valid JSON.",
        )
    })?;

    // Unwrap SNS Type=Notification envelope without fetching SubscribeURL / SigningCertURL.
    if let Some(sns_type) = val.get("Type").and_then(serde_json::Value::as_str) {
        if sns_type == "SubscriptionConfirmation" || sns_type == "UnsubscribeConfirmation" {
            return Ok(Vec::new());
        }
        if sns_type == "Notification" {
            let inner = val
                .get("Message")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    AppError::validation(
                        "payload",
                        "invalid_payload",
                        "SNS Notification missing string Message field.",
                    )
                })?;
            let inner_val: serde_json::Value = serde_json::from_str(inner).map_err(|_| {
                AppError::validation(
                    "payload",
                    "invalid_payload",
                    "SNS Message field is not valid JSON.",
                )
            })?;
            return parse_ses_envelope(inner_val);
        }
    }

    if val.get("events").is_some() {
        let batch: CanonicalBatchInput = serde_json::from_value(val).map_err(|_| {
            AppError::validation(
                "events",
                "invalid_payload",
                "Invalid canonical batch event payload.",
            )
        })?;
        if batch.events.len() > MAX_WEBHOOK_EVENTS_PER_BATCH {
            return Err(AppError::validation(
                "events",
                "too_many_items",
                "Webhook batch exceeds maximum of 100 events.",
            ));
        }
        return batch.events.into_iter().map(normalize_canonical).collect();
    }

    if val.get("provider_event_id").is_some() {
        let single: CanonicalEventInput = serde_json::from_value(val).map_err(|_| {
            AppError::validation(
                "payload",
                "invalid_payload",
                "Invalid canonical delivery event payload.",
            )
        })?;
        return Ok(vec![normalize_canonical(single)?]);
    }

    if val.get("eventType").is_some() || val.get("notificationType").is_some() {
        return parse_ses_envelope(val);
    }

    Err(AppError::validation(
        "payload",
        "invalid_payload",
        "Unrecognized delivery webhook payload format.",
    ))
}

async fn resolve_email_notification_id<C: ConnectionTrait>(
    db: &C,
    message_id: Option<&str>,
) -> Result<Option<i64>, AppError> {
    let Some(mid) = message_id else {
        return Ok(None);
    };
    let candidates = message_id_candidates(mid);
    if candidates.is_empty() {
        return Ok(None);
    }
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"SELECT id
  FROM email_notifications
 WHERE message_id = ANY($1::text[])
 LIMIT 1",
            vec![Value::from(candidates)],
        ))
        .await?;
    Ok(match row {
        Some(r) => Some(r.try_get::<i64>("", "id")?),
        None => None,
    })
}

async fn disable_marketing_preference_on_complaint<C: ConnectionTrait>(
    db: &C,
    email_normalized: &str,
) -> Result<(), AppError> {
    db.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"UPDATE notification_preferences np
   SET email_enabled = false,
       updated_at = now()
  FROM users u
 WHERE u.id = np.user_id
   AND lower(btrim(u.email)) = $1::varchar
   AND np.notification_type = 'event_published'
   AND np.email_enabled = true",
        vec![email_normalized.into()],
    ))
    .await?;
    Ok(())
}

/// Authenticate, parse, and transactionally ingest email delivery webhook events (`API-122`).
///
/// # Errors
/// - `503 service_unavailable` when `settings.mail.webhook_enabled == false`.
/// - `401 invalid_webhook_signature` on HMAC or timestamp replay failure.
/// - `400 validation_failed` on malformed JSON payload.
pub async fn ingest_webhook_events(
    ctx: &AppContext,
    signature_header: Option<&str>,
    raw_body: &[u8],
) -> Result<WebhookIngestResultView, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.mail.webhook_enabled {
        return Err(AppError::ServiceUnavailable(
            "email delivery webhook is disabled".to_string(),
        ));
    }

    let now_unix = Utc::now().timestamp();
    verify_webhook_signature(
        settings.mail.webhook_secret.expose(),
        signature_header,
        raw_body,
        now_unix,
        settings.mail.webhook_replay_window_seconds,
    )?;

    let events = parse_webhook_events(raw_body)?;
    if events.len() > MAX_WEBHOOK_EVENTS_PER_BATCH {
        return Err(AppError::validation(
            "events",
            "too_many_items",
            "Webhook batch exceeds maximum of 100 events.",
        ));
    }

    let received = events.len();
    let mut recorded = 0usize;
    let mut duplicates = 0usize;
    let mut suppressed = 0usize;
    let mut complaints = 0usize;

    let tx = begin_locking_tx(&ctx.db).await?;
    for ev in events {
        let email_notif_id = resolve_email_notification_id(&tx, ev.message_id.as_deref()).await?;
        let inserted = email_delivery_events::Model::insert_event_if_new_in_tx(
            &tx,
            &ev.provider_event_id,
            ev.event_type,
            &ev.email_normalized,
            email_notif_id,
            ev.diagnostic_code.as_deref(),
            ev.occurred_at,
        )
        .await?;

        if inserted.is_none() {
            duplicates += 1;
            continue;
        }
        recorded += 1;

        match ev.event_type {
            DeliveryEventType::SoftBounce => {}
            DeliveryEventType::HardBounce => {
                email_suppressions::Model::upsert_active_in_tx(
                    &tx,
                    &ev.email_normalized,
                    SuppressionReason::HardBounce,
                    SuppressionSource::Webhook,
                    ev.diagnostic_code.as_deref(),
                )
                .await?;
                suppressed += 1;
            }
            DeliveryEventType::Complaint => {
                email_suppressions::Model::upsert_active_in_tx(
                    &tx,
                    &ev.email_normalized,
                    SuppressionReason::Complaint,
                    SuppressionSource::Webhook,
                    ev.diagnostic_code.as_deref(),
                )
                .await?;
                disable_marketing_preference_on_complaint(&tx, &ev.email_normalized).await?;
                suppressed += 1;
                complaints += 1;
            }
        }
    }
    tx.commit().await?;

    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:health",
        EventAudience::AdminOnly,
    );
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );

    Ok(WebhookIngestResultView {
        received,
        recorded,
        duplicates,
        suppressed,
        complaints,
    })
}

/// Record a synchronous `SMTP 5xx` hard bounce strictly for `"smtp_permanent"` or
/// `"invalid_address"` rejections (never for `"render_error"`, `"message_build_error"`, or
/// `"mailer_not_configured"`).
///
/// # Errors
/// Propagates database errors; workers normally log errors and keep permanent failure result.
pub async fn record_smtp_permanent_bounce(
    db: &DatabaseConnection,
    recipient_email: &str,
    message_id: Option<&str>,
    email_notification_id: Option<i64>,
    raw_diagnostic: Option<&str>,
    event_key: &str,
) -> Result<(), AppError> {
    let normalized = normalize_email(recipient_email);
    if normalized.len() < 3 || normalized.len() > 320 || !normalized.contains('@') {
        return Ok(());
    }
    let diagnostic = raw_diagnostic
        .and_then(sanitize_diagnostic_code)
        .or_else(|| Some("smtp_permanent".to_string()));
    let provider_event_id: String = format!("smtp_5xx:{event_key}").chars().take(128).collect();

    let tx = begin_locking_tx(db).await?;
    let notif_id = match email_notification_id {
        Some(id) => Some(id),
        None => resolve_email_notification_id(&tx, message_id).await?,
    };
    let inserted = email_delivery_events::Model::insert_event_if_new_in_tx(
        &tx,
        &provider_event_id,
        DeliveryEventType::HardBounce,
        &normalized,
        notif_id,
        diagnostic.as_deref(),
        None,
    )
    .await?;
    if inserted.is_some() {
        email_suppressions::Model::upsert_active_in_tx(
            &tx,
            &normalized,
            SuppressionReason::HardBounce,
            SuppressionSource::Smtp5xx,
            diagnostic.as_deref(),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Admin search/list (`API-123`).
///
/// # Errors
/// Returns `400 validation_failed` on invalid filters or `500` on DB error.
pub async fn list_suppressions(
    ctx: &AppContext,
    raw_status: Option<&str>,
    raw_reason: Option<&str>,
    raw_q: Option<&str>,
    page: PageParams,
) -> Result<EmailSuppressionListResponse, AppError> {
    let status = raw_status
        .map(str::parse::<SuppressionStatusFilter>)
        .transpose()?;
    let reason = raw_reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<SuppressionReason>)
        .transpose()?;
    let q = match raw_q.map(str::trim).filter(|s| !s.is_empty()) {
        Some(val) => {
            if val.chars().any(char::is_control) {
                return Err(AppError::validation(
                    "q",
                    "invalid_search_query",
                    "Search query cannot contain control characters.",
                ));
            }
            if val.chars().count() > SEARCH_QUERY_MAX {
                return Err(AppError::validation(
                    "q",
                    "length",
                    "Search query cannot exceed 120 characters.",
                ));
            }
            Some(val.to_string())
        }
        None => None,
    };

    let filter = SuppressionFilter { status, reason, q };
    let (rows, meta, active_total) =
        email_suppressions::Model::list_filtered(&ctx.db, &filter, page).await?;

    let lifted_ids: Vec<i64> = rows.iter().filter_map(|r| r.lifted_by).collect();
    let actor_map: HashMap<i64, (Uuid, String)> = if lifted_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(lifted_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|u| (u.id, (u.pid, u.name)))
            .collect()
    };

    let data = rows
        .into_iter()
        .map(|row| {
            let actor = row.lifted_by.and_then(|uid| actor_map.get(&uid).cloned());
            EmailSuppressionView::new(&row, actor)
        })
        .collect();

    Ok(EmailSuppressionListResponse {
        data,
        meta,
        summary: EmailSuppressionSummaryView { active_total },
    })
}

/// Lift an active email suppression in place (`API-124`).
///
/// # Errors
/// - `400 validation_failed` on invalid UUID or `lift_reason`.
/// - `404 not_found` when suppression UUID does not exist.
/// - `409 suppression_already_lifted` when already lifted.
pub async fn lift_suppression(
    ctx: &AppContext,
    admin: &Actor,
    suppression_id_raw: &str,
    raw_reason: &str,
) -> Result<EmailSuppressionView, AppError> {
    let pid = Uuid::parse_str(suppression_id_raw.trim()).map_err(|_| {
        AppError::validation(
            "suppression_id",
            "invalid_uuid",
            "Suppression ID must be a valid UUID.",
        )
    })?;

    if raw_reason.chars().any(char::is_control) {
        return Err(AppError::validation(
            "lift_reason",
            "invalid_lift_reason",
            "Lift reason must be a single line without control characters.",
        ));
    }
    let clean_reason = raw_reason.trim();
    let len = clean_reason.chars().count();
    if !(LIFT_REASON_MIN..=LIFT_REASON_MAX).contains(&len) {
        return Err(AppError::validation(
            "lift_reason",
            "length",
            "Lift reason must be between 3 and 500 characters.",
        ));
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let row = email_suppressions::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let updated = email_suppressions::Model::lift_in_tx(&tx, row, admin.id, clean_reason).await?;
    let lifted_actor = users::Entity::find_by_id(admin.id)
        .one(&tx)
        .await?
        .map(|u| (u.pid, u.name));
    tx.commit().await?;

    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:health",
        EventAudience::AdminOnly,
    );

    Ok(EmailSuppressionView::new(&updated, lifted_actor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_hmac_verification_accepts_valid_and_rejects_tamper_or_replay() {
        let secret = "test-webhook-secret-with-at-least-32-bytes";
        let body = br#"{"provider_event_id":"ev_1","event_type":"hard_bounce","email":"bounced@example.test"}"#;
        let now = 1_750_000_000i64;
        let sig = sign_webhook_payload(secret, now, body);

        assert!(verify_webhook_signature(secret, Some(&sig), body, now + 100, 300).is_ok());
        assert!(verify_webhook_signature(secret, Some(&sig), body, now - 100, 300).is_ok());

        // Expired timestamp (> 300s)
        assert!(matches!(
            verify_webhook_signature(secret, Some(&sig), body, now + 301, 300),
            Err(AppError::InvalidWebhookSignature)
        ));
        // Tampered body
        let mut tampered = body.to_vec();
        tampered[10] = b'X';
        assert!(matches!(
            verify_webhook_signature(secret, Some(&sig), &tampered, now, 300),
            Err(AppError::InvalidWebhookSignature)
        ));
        // Wrong secret
        assert!(matches!(
            verify_webhook_signature(
                "other-secret-that-is-32-bytes-long",
                Some(&sig),
                body,
                now,
                300
            ),
            Err(AppError::InvalidWebhookSignature)
        ));
        // Missing header
        assert!(matches!(
            verify_webhook_signature(secret, None, body, now, 300),
            Err(AppError::InvalidWebhookSignature)
        ));
    }

    #[test]
    fn parse_webhook_events_handles_canonical_and_sns_ses_without_network_fetch() {
        let canonical = br#"{"provider_event_id":"evt-1","event_type":"hard_bounce","email":" Alice@Example.COM ","diagnostic_code":"550 5.1.1 <Alice@Example.COM> unknown"}"#;
        let parsed = parse_webhook_events(canonical).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].email_normalized, "alice@example.com");
        assert_eq!(parsed[0].event_type, DeliveryEventType::HardBounce);
        assert!(!parsed[0].diagnostic_code.as_deref().unwrap().contains('@'));

        let sns = br#"{
          "Type": "Notification",
          "MessageId": "sns-1",
          "SubscribeURL": "https://evil.internal/ssrf-should-never-be-fetched",
          "Message": "{\"eventType\":\"Bounce\",\"mail\":{\"messageId\":\"<en-123@example.test>\"},\"bounce\":{\"bounceType\":\"Permanent\",\"feedbackId\":\"fb-1\",\"timestamp\":\"2026-11-20T00:00:00Z\",\"bouncedRecipients\":[{\"emailAddress\":\"Dead@Example.org\",\"diagnosticCode\":\"550 user unknown Dead@Example.org\"}]}}"
        }"#;
        let parsed_sns = parse_webhook_events(sns).unwrap();
        assert_eq!(parsed_sns.len(), 1);
        assert_eq!(parsed_sns[0].provider_event_id, "ses:fb-1:0");
        assert_eq!(parsed_sns[0].email_normalized, "dead@example.org");
        assert_eq!(parsed_sns[0].event_type, DeliveryEventType::HardBounce);
        assert_eq!(
            parsed_sns[0].message_id.as_deref(),
            Some("<en-123@example.test>")
        );

        let sub_confirm =
            br#"{"Type":"SubscriptionConfirmation","SubscribeURL":"https://evil.internal/ssrf"}"#;
        assert!(parse_webhook_events(sub_confirm).unwrap().is_empty());
    }
}
