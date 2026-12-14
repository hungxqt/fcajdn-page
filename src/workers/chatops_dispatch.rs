//! `ChatOpsDispatchWorker` (`P3-F03`): isolated outbound HTTP delivery worker.
//!
//! Security & reliability invariants:
//! - Isolated from transactional SMTP workers (`SendEmailNotificationWorker`).
//! - PostgreSQL owns retries, backoff, lease fencing, per-endpoint pacing, and circuit-breaking;
//!   Loco queue retries remain disabled (`max_retries() == 0`).
//! - Webhook URLs and Telegram bot tokens are decrypted solely inside this worker and never logged.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker, Error, Result};
use sea_orm::EntityTrait;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    models::{chatops_deliveries, chatops_endpoints},
    services::{
        chatops::{
            crypto::{open_secret, ChatopsEncryptionKey},
            formatters::{format_provider_payload, ChatopsAlertPayload},
        },
        egress_guard::{dispatch_json, redact_sensitive_substrings, ChatopsTestEndpointOverride},
    },
    settings::AppSettings,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatOpsDispatchArgs {
    pub delivery_id: i64,
}

impl ChatOpsDispatchArgs {
    #[must_use]
    pub fn unique_key(&self) -> String {
        format!("chatops:{}", self.delivery_id)
    }
}

pub struct ChatOpsDispatchWorker {
    pub ctx: AppContext,
}

#[async_trait]
impl BackgroundWorker<ChatOpsDispatchArgs> for ChatOpsDispatchWorker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    // DB owns the retry schedule, backoff, and lease reclamation (`max_retries == 0`).

    async fn perform(&self, args: ChatOpsDispatchArgs) -> Result<()> {
        let started = Instant::now();
        let outcome = dispatch_delivery_once(&self.ctx, args.delivery_id).await;
        match &outcome {
            Ok(status) => {
                tracing::info!(
                    worker = "ChatOpsDispatchWorker",
                    delivery_id = args.delivery_id,
                    outcome = status,
                    duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    "chatops delivery run finished"
                );
            }
            Err(err) => {
                tracing::error!(
                    worker = "ChatOpsDispatchWorker",
                    delivery_id = args.delivery_id,
                    error = %err,
                    duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    "chatops delivery run errored; lease will reclaim if active"
                );
            }
        }
        outcome.map(|_| ())
    }
}

/// Compute exponential backoff (`15s, 60s, 300s, 900s, 1800s` at defaults) or honor provider
/// `Retry-After` clamped to `[1, retry_max_seconds]`.
#[must_use]
pub fn compute_backoff_seconds(
    attempt_count: i16,
    retry_base_seconds: u64,
    retry_max_seconds: u64,
    retry_after_seconds: Option<u64>,
) -> u64 {
    let exp = match attempt_count.max(1) {
        1 => retry_base_seconds,
        2 => retry_base_seconds.saturating_mul(4),
        3 => retry_base_seconds.saturating_mul(20),
        4 => retry_base_seconds.saturating_mul(60),
        _ => retry_base_seconds.saturating_mul(120),
    }
    .min(retry_max_seconds);
    match retry_after_seconds {
        Some(ra) => ra.clamp(1, retry_max_seconds).max(exp),
        None => exp,
    }
}

/// Execute a single lease-fenced delivery attempt for `delivery_id` and return the outcome label.
///
/// # Errors
/// Returns Loco `Error` only on unexpected DB failure (allowing `chatops_sweep` to reclaim expired leases).
pub async fn dispatch_delivery_once(ctx: &AppContext, delivery_id: i64) -> Result<&'static str> {
    let settings = AppSettings::get(ctx)?;
    if !settings.chatops.enabled {
        return Ok("disabled_globally");
    }

    let db = &ctx.db;
    let Some(pre) = chatops_deliveries::Entity::find_by_id(delivery_id)
        .one(db)
        .await
        .map_err(|e| Error::Message(format!("chatops lookup failed: {e}")))?
    else {
        return Ok("noop_missing");
    };

    // Enforce per-endpoint rate pacing BEFORE claiming/consuming an attempt.
    match chatops_endpoints::try_acquire_pacing_slot(
        db,
        pre.endpoint_id,
        settings.chatops.min_endpoint_interval_ms,
    )
    .await
    .map_err(|e| Error::Message(format!("chatops pacing check failed: {e}")))?
    {
        None => {
            let _ = chatops_deliveries::fail_if_endpoint_disabled(db, delivery_id)
                .await
                .map_err(|e| Error::Message(format!("chatops fail_disabled failed: {e}")))?;
            return Ok("endpoint_disabled");
        }
        Some(false) => {
            let _ = chatops_deliveries::defer_for_pacing(
                db,
                delivery_id,
                settings.chatops.min_endpoint_interval_ms,
            )
            .await
            .map_err(|e| Error::Message(format!("chatops defer_pacing failed: {e}")))?;
            return Ok("deferred_pacing");
        }
        Some(true) => {}
    }

    let lease_token = Uuid::new_v4();
    let Some(claimed) =
        chatops_deliveries::claim(db, delivery_id, lease_token, settings.chatops.lease_seconds)
            .await
            .map_err(|e| Error::Message(format!("chatops claim failed: {e}")))?
    else {
        return Ok("noop_not_claimable");
    };

    let Some(endpoint) = chatops_endpoints::find_by_id(db, claimed.endpoint_id)
        .await
        .map_err(|e| Error::Message(format!("chatops endpoint reload failed: {e}")))?
    else {
        let _ = chatops_deliveries::fail_if_endpoint_disabled(db, claimed.id).await;
        return Ok("endpoint_missing");
    };

    if !endpoint.is_enabled {
        let _ = chatops_deliveries::fail_if_endpoint_disabled(db, claimed.id).await;
        return Ok("endpoint_disabled");
    }

    let Some(provider) = endpoint.parsed_provider() else {
        let _ = chatops_deliveries::mark_permanent_failure(
            db,
            claimed.id,
            lease_token,
            None,
            "invalid_provider",
            "Unknown endpoint provider",
        )
        .await;
        return Ok("failed");
    };

    let Ok(alert) = serde_json::from_value::<ChatopsAlertPayload>(claimed.payload_json.clone())
    else {
        let _ = chatops_deliveries::mark_permanent_failure(
            db,
            claimed.id,
            lease_token,
            None,
            "invalid_payload",
            "Stored delivery alert payload could not be decoded",
        )
        .await;
        return Ok("failed");
    };

    let enc_key = match ChatopsEncryptionKey::from_settings(&settings.chatops) {
        Ok(k) => k,
        Err(_) => {
            let _ = chatops_deliveries::mark_permanent_failure(
                db,
                claimed.id,
                lease_token,
                None,
                "encryption_not_configured",
                "ChatOps encryption key is unavailable in worker",
            )
            .await;
            return Ok("failed");
        }
    };

    let Ok(secret) = open_secret(
        &enc_key,
        endpoint.pid,
        &endpoint.secret_ciphertext,
        &endpoint.secret_nonce,
    ) else {
        let _ = chatops_deliveries::mark_permanent_failure(
            db,
            claimed.id,
            lease_token,
            None,
            "decrypt_failed",
            "Unable to decrypt stored ChatOps endpoint credential",
        )
        .await;
        return Ok("failed");
    };

    let provider_payload = format_provider_payload(
        provider,
        &alert,
        &settings.frontend_url,
        endpoint.telegram_chat_id,
        endpoint.telegram_thread_id,
    );

    let test_override = ctx
        .shared_store
        .get::<Arc<ChatopsTestEndpointOverride>>()
        .map(|arc| (*arc).clone());

    let connect_timeout = Duration::from_secs(settings.chatops.connect_timeout_seconds);
    let request_timeout = Duration::from_secs(settings.chatops.http_timeout_seconds);

    let dispatch_result = dispatch_json(
        provider.into_egress_provider(),
        secret.expose(),
        &provider_payload,
        connect_timeout,
        request_timeout,
        test_override.as_ref(),
    )
    .await;

    // Ensure secret is explicitly dropped right after HTTP dispatch before handling outcomes.
    drop(secret);

    match dispatch_result {
        Ok(resp) => {
            let status_code = resp.http_status;
            let status_i16 = i16::try_from(status_code).ok();
            if (200..300).contains(&status_code) {
                let wrote = chatops_deliveries::mark_sent(
                    db,
                    claimed.id,
                    lease_token,
                    status_i16.unwrap_or(200),
                )
                .await
                .map_err(|e| Error::Message(format!("chatops mark_sent failed: {e}")))?;
                if !wrote {
                    return Ok("lease_lost");
                }
                if let Err(err) = chatops_endpoints::record_delivery_success(db, endpoint.id).await
                {
                    tracing::warn!(
                        endpoint_pid = %endpoint.pid,
                        error = %err,
                        "failed to reset consecutive_failures on endpoint"
                    );
                }
                return Ok("sent");
            }

            let error_code = format!("http_{status_code}");
            let safe_summary = redact_sensitive_substrings(
                &format!("HTTP {status_code}: {}", resp.body_snippet),
                &[],
            );
            let safe_summary = if safe_summary.is_empty() {
                format!("Provider returned HTTP {status_code}")
            } else {
                safe_summary
            };

            let is_transient =
                status_code == 429 || status_code == 408 || (500..=599).contains(&status_code);
            if is_transient {
                let delay = compute_backoff_seconds(
                    claimed.attempt_count,
                    settings.chatops.retry_base_seconds,
                    settings.chatops.retry_max_seconds,
                    resp.retry_after_seconds,
                );
                let res = chatops_deliveries::mark_transient_outcome(
                    db,
                    claimed.id,
                    lease_token,
                    delay,
                    status_i16,
                    &error_code,
                    &safe_summary,
                )
                .await
                .map_err(|e| Error::Message(format!("chatops mark_transient failed: {e}")))?;
                return Ok(match res {
                    Some(true) => "retry",
                    Some(false) => "failed_exhausted",
                    None => "lease_lost",
                });
            }

            // Permanent 4xx (400, 401, 403, 404, 410, etc.) -> fail immediately + advance circuit breaker.
            let wrote = chatops_deliveries::mark_permanent_failure(
                db,
                claimed.id,
                lease_token,
                status_i16,
                &error_code,
                &safe_summary,
            )
            .await
            .map_err(|e| Error::Message(format!("chatops mark_permanent failed: {e}")))?;
            if !wrote {
                return Ok("lease_lost");
            }
            if let Ok(true) = chatops_endpoints::record_permanent_failure(
                db,
                endpoint.id,
                settings.chatops.max_consecutive_permanent_failures,
            )
            .await
            {
                tracing::warn!(
                    endpoint_pid = %endpoint.pid,
                    provider = endpoint.provider,
                    threshold = settings.chatops.max_consecutive_permanent_failures,
                    "ChatOps endpoint auto-disabled after consecutive permanent failures"
                );
            }
            Ok("failed_permanent")
        }
        Err((err_code, err_summary)) => {
            let is_permanent = matches!(
                err_code.as_str(),
                "egress_blocked" | "redirect_blocked" | "client_init_error"
            );
            if is_permanent {
                let wrote = chatops_deliveries::mark_permanent_failure(
                    db,
                    claimed.id,
                    lease_token,
                    None,
                    &err_code,
                    &err_summary,
                )
                .await
                .map_err(|e| Error::Message(format!("chatops mark_permanent failed: {e}")))?;
                if !wrote {
                    return Ok("lease_lost");
                }
                let _ = chatops_endpoints::record_permanent_failure(
                    db,
                    endpoint.id,
                    settings.chatops.max_consecutive_permanent_failures,
                )
                .await;
                Ok("failed_blocked")
            } else {
                let delay = compute_backoff_seconds(
                    claimed.attempt_count,
                    settings.chatops.retry_base_seconds,
                    settings.chatops.retry_max_seconds,
                    None,
                );
                let res = chatops_deliveries::mark_transient_outcome(
                    db,
                    claimed.id,
                    lease_token,
                    delay,
                    None,
                    &err_code,
                    &err_summary,
                )
                .await
                .map_err(|e| Error::Message(format!("chatops mark_transient failed: {e}")))?;
                Ok(match res {
                    Some(true) => "retry",
                    Some(false) => "failed_exhausted",
                    None => "lease_lost",
                })
            }
        }
    }
}
