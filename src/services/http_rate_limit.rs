//! Privacy-preserving, multi-replica HTTP rate limiting backed by `UNLOGGED TABLE http_rate_limits`
//! (`Wave 4 — Finding 28`).
//!
//! Keys never contain plaintext emails or raw IP addresses:
//! - IPs are canonicalized (`IPv4` or `/64` `IPv6` prefix) and blinded with a 128-bit domain-separated
//!   `HMAC-SHA256` prefix (`ip_hmac:<32-hex>:<scope>`).
//! - Emails are normalized (`trim` + ASCII lowercase) and blinded (`email_hmac:<32-hex>:<scope>`).
//! - Authenticated endpoints key on immutable surrogate `user:<actor.id>:<scope>` (or + `:event:<pid>`).

use std::net::{IpAddr, Ipv6Addr};

use axum::{
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    Json as AxumJson,
};
use hmac::{Hmac, Mac};
use loco_rs::{app::AppContext, controller::middleware::remote_ip::RemoteIP};
use serde_json::json;
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::http_rate_limits::{Model as RateLimitModel, RateLimitDecision},
    settings::{AppSettings, BucketRule, HttpRateLimitSettings},
};

type HmacSha256 = Hmac<Sha256>;

const SUBKEY_DERIVATION_CONTEXT: &[u8] = b"fcaj-http-rl-v1:subkey";

/// Named rate-limit scopes matching `settings.http_rate_limit.<scope>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitScope {
    AuthInitIp,
    AuthIp,
    AuthRegisterIp,
    AuthForgotPasswordIp,
    AuthRegisterEmail,
    AuthResendVerificationEmail,
    AuthLoginEmail,
    AuthForgotPasswordEmail,
    AuthTokenIp,
    SensitiveAccount,
    UnsubscribeIp,
    UnsubscribeUser,
    CertificateVerifyIp,
    RegistrationsAndSubmissions,
    Feedback,
    CheckInInvalid,
    LiveReaction,
    CalendarFeedIp,
    PublicCalendarFeedIp,
    PublicMemberProfileIp,
    CalendarFeedRotate,
    OauthStartIp,
    OauthCallbackIp,
    StepUpIp,
    AccountSwitch,
    AccountGroupMutation,
    LuckyDrawMutate,
    ReferralCodeMutate,
    RsvpReconfirmIp,
    EventPhotoUpload,
    PhotoTakedownCreate,
    FeedbackDigestExport,
    LabChecklistToggle,
    DirectoryBrowse,
    DirectoryConsent,
    LivePollVote,
    LivePollRead,
    AdminPrepMutation,
    AdminSponsorMutation,
    SponsorLogoUpload,
    KioskPinVerify,
    KioskLookup,
    BadgeExport,
    ChatopsMutation,
    ChatopsTestPing,
    VolunteerApply,
    TopicBankCreate,
    TopicBankMutate,
    TopicBankVote,
    TopicBankSimilar,
    PublicSlideDownloadIp,
    ResourceTrackIp,
    ResourceReport,
    PublicImpactIp,
    EventRecommendationsIp,
}

impl RateLimitScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuthInitIp => "auth_init_ip",
            Self::AuthIp => "auth_ip",
            Self::AuthRegisterIp => "auth_register_ip",
            Self::AuthForgotPasswordIp => "auth_forgot_password_ip",
            Self::AuthRegisterEmail => "auth_register_email",
            Self::AuthResendVerificationEmail => "auth_resend_verification_email",
            Self::AuthLoginEmail => "auth_login_email",
            Self::AuthForgotPasswordEmail => "auth_forgot_password_email",
            Self::AuthTokenIp => "auth_token_ip",
            Self::SensitiveAccount => "sensitive_account",
            Self::UnsubscribeIp => "unsubscribe_ip",
            Self::UnsubscribeUser => "unsubscribe_user",
            Self::CertificateVerifyIp => "certificate_verify_ip",
            Self::RegistrationsAndSubmissions => "registrations_and_submissions",
            Self::Feedback => "feedback",
            Self::CheckInInvalid => "check_in_invalid",
            Self::LiveReaction => "live_reaction",
            Self::CalendarFeedIp => "calendar_feed_ip",
            Self::CalendarFeedRotate => "calendar_feed_rotate",
            Self::OauthStartIp => "oauth_start_ip",
            Self::OauthCallbackIp => "oauth_callback_ip",
            Self::StepUpIp => "step_up_ip",
            Self::AccountSwitch => "account_switch",
            Self::AccountGroupMutation => "account_group_mutation",
            Self::LuckyDrawMutate => "lucky_draw_mutate",
            Self::ReferralCodeMutate => "referral_code_mutate",
            Self::RsvpReconfirmIp => "rsvp_reconfirm_ip",
            Self::EventPhotoUpload => "event_photo_upload",
            Self::PhotoTakedownCreate => "photo_takedown_create",
            Self::FeedbackDigestExport => "feedback_digest_export",
            Self::LabChecklistToggle => "lab_checklist_toggle",
            Self::DirectoryBrowse => "directory_browse",
            Self::DirectoryConsent => "directory_consent",
            Self::LivePollVote => "live_poll_vote",
            Self::LivePollRead => "live_poll_read",
            Self::AdminPrepMutation => "admin_prep_mutation",
            Self::AdminSponsorMutation => "admin_sponsor_mutation",
            Self::SponsorLogoUpload => "sponsor_logo_upload",
            Self::KioskPinVerify => "kiosk_pin_verify",
            Self::KioskLookup => "kiosk_lookup",
            Self::BadgeExport => "badge_export",
            Self::ChatopsMutation => "chatops_mutation",
            Self::ChatopsTestPing => "chatops_test_ping",
            Self::VolunteerApply => "volunteer_apply",
            Self::TopicBankCreate => "topic_bank_create",
            Self::TopicBankMutate => "topic_bank_mutate",
            Self::TopicBankVote => "topic_bank_vote",
            Self::TopicBankSimilar => "topic_bank_similar",
            Self::PublicSlideDownloadIp => "public_slide_download_ip",
            Self::ResourceTrackIp => "resource_track_ip",
            Self::ResourceReport => "resource_report",
            Self::PublicCalendarFeedIp => "public_calendar_feed_ip",
            Self::PublicMemberProfileIp => "public_member_profile_ip",
            Self::PublicImpactIp => "public_impact_ip",
            Self::EventRecommendationsIp => "event_recommendations_ip",
        }
    }

    #[must_use]
    pub const fn rule(self, settings: &HttpRateLimitSettings) -> BucketRule {
        match self {
            Self::AuthInitIp => settings.auth_init_ip,
            Self::AuthIp => settings.auth_ip,
            Self::AuthRegisterIp => settings.auth_register_ip,
            Self::AuthForgotPasswordIp => settings.auth_forgot_password_ip,
            Self::AuthRegisterEmail
            | Self::AuthResendVerificationEmail
            | Self::AuthLoginEmail
            | Self::AuthForgotPasswordEmail => settings.auth_email,
            Self::AuthTokenIp => settings.auth_token_ip,
            Self::SensitiveAccount => settings.sensitive_account,
            Self::UnsubscribeIp | Self::UnsubscribeUser => settings.unsubscribe,
            Self::CertificateVerifyIp => settings.certificate_verify,
            Self::RegistrationsAndSubmissions => settings.registrations_and_submissions,
            Self::Feedback => settings.feedback,
            Self::CheckInInvalid => settings.check_in_invalid,
            Self::LiveReaction => settings.live_reactions,
            Self::CalendarFeedIp => settings.certificate_verify,
            Self::CalendarFeedRotate => settings.sensitive_account,
            Self::OauthStartIp => settings.oauth_start_ip,
            Self::OauthCallbackIp => settings.oauth_callback_ip,
            Self::StepUpIp => settings.step_up_ip,
            Self::AccountSwitch => settings.account_switch,
            Self::AccountGroupMutation => settings.account_group_mutation,
            Self::LuckyDrawMutate => settings.lucky_draw_mutate,
            Self::ReferralCodeMutate => settings.referral_code_mutate,
            Self::RsvpReconfirmIp => settings.rsvp_reconfirm_ip,
            Self::EventPhotoUpload => settings.event_photo_upload,
            Self::PhotoTakedownCreate => settings.photo_takedown_create,
            Self::FeedbackDigestExport => settings.feedback_digest_export,
            Self::LabChecklistToggle => settings.lab_checklist_toggle,
            Self::DirectoryBrowse => settings.directory_browse,
            Self::DirectoryConsent => settings.directory_consent,
            Self::LivePollVote => settings.live_poll_vote,
            Self::LivePollRead => settings.live_poll_read,
            Self::AdminPrepMutation => settings.admin_prep_mutation,
            Self::AdminSponsorMutation => settings.admin_sponsor_mutation,
            Self::SponsorLogoUpload => settings.sponsor_logo_upload,
            Self::KioskPinVerify => settings.kiosk_pin_verify,
            Self::KioskLookup => settings.kiosk_lookup,
            Self::BadgeExport => settings.badge_export,
            Self::ChatopsMutation => settings.chatops_mutation,
            Self::ChatopsTestPing => settings.chatops_test_ping,
            Self::VolunteerApply => settings.volunteer_apply,
            Self::TopicBankCreate => settings.topic_bank_create,
            Self::TopicBankMutate => settings.topic_bank_mutate,
            Self::TopicBankVote => settings.topic_bank_vote,
            Self::TopicBankSimilar => settings.topic_bank_similar,
            Self::PublicSlideDownloadIp => settings.public_slide_download_ip,
            Self::ResourceTrackIp => settings.resource_track_ip,
            Self::ResourceReport => settings.resource_report,
            Self::PublicCalendarFeedIp => settings.public_calendar_feed_ip,
            Self::PublicMemberProfileIp => settings.public_member_profile_ip,
            Self::PublicImpactIp => settings.public_impact_ip,
            Self::EventRecommendationsIp => settings.event_recommendations_ip,
        }
    }
}

/// Ready-to-render `429 rate_limited` response payload preserving `Retry-After` and `no-store`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitExceeded {
    pub scope: RateLimitScope,
    pub retry_after_seconds: u64,
}

impl IntoResponse for RateLimitExceeded {
    fn into_response(self) -> Response {
        let retry_secs = self.retry_after_seconds.max(1);
        (
            StatusCode::TOO_MANY_REQUESTS,
            [
                (header::RETRY_AFTER, retry_secs.to_string()),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            AxumJson(json!({
                "error": "rate_limited",
                "description": "Too many requests. Try again later.",
                "errors": { "retry_after_seconds": retry_secs },
            })),
        )
            .into_response()
    }
}

/// Derive a 32-byte key from `RATE_LIMIT_KEY_SECRET`, falling back to domain-separated
/// `HMAC-SHA256(UNSUBSCRIBE_TOKEN_SECRET, "fcaj-http-rl-v1:subkey")`.
fn derive_hmac_key(settings: &AppSettings) -> [u8; 32] {
    let explicit = settings.http_rate_limit.key_secret.expose().trim();
    if !explicit.is_empty() {
        let mut mac = HmacSha256::new_from_slice(explicit.as_bytes())
            .expect("HMAC accepts arbitrary key lengths");
        mac.update(b"fcaj-http-rl-v1:explicit");
        return mac.finalize().into_bytes().into();
    }
    let fallback = settings.notifications.unsubscribe_token_secret.expose();
    let mut mac = HmacSha256::new_from_slice(fallback.as_bytes())
        .expect("HMAC accepts arbitrary key lengths");
    mac.update(SUBKEY_DERIVATION_CONTEXT);
    mac.finalize().into_bytes().into()
}

fn blinded_prefix_hex(settings: &AppSettings, domain: &str, value: &str) -> String {
    let key = derive_hmac_key(settings);
    let mut mac = HmacSha256::new_from_slice(&key).expect("HMAC accepts 32-byte keys");
    mac.update(domain.as_bytes());
    mac.update(&[0u8]);
    mac.update(value.as_bytes());
    let digest = mac.finalize().into_bytes();
    hex::encode(&digest[..16])
}

/// Keyed hash of the caller's canonical IP for `account_session_audit_logs.ip_hash`
/// (32 lowercase hex characters). The `account_audit_ip` domain keeps it unlinkable to the
/// rate-limit bucket keys of the same address (ADR-multi-account 3.3).
#[must_use]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "used by services::account_sessions in Multi-account Switch phase 2"
    )
)]
pub(crate) fn blind_ip_for_audit(settings: &AppSettings, ip: RemoteIP) -> Option<String> {
    Some(blinded_prefix_hex(
        settings,
        "account_audit_ip",
        &canonical_client_ip(ip)?,
    ))
}

/// Canonicalize a client IP (`IPv4` or `/64` masked `IPv6` prefix) so dynamic IPv6 SLAAC
/// hosts cannot rotate addresses inside the same subscriber allocation to bypass limits.
#[must_use]
pub fn canonical_client_ip(ip: RemoteIP) -> Option<String> {
    let addr = match ip {
        RemoteIP::Forwarded(addr) | RemoteIP::Socket(addr) => addr,
        RemoteIP::None => return None,
    };
    Some(match addr {
        IpAddr::V4(v4) => format!("v4:{v4}"),
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                format!("v4:{mapped_v4}")
            } else {
                let prefix = Ipv6Addr::from(u128::from(v6) & (!0u128 << 64));
                format!("v6:{prefix}/64")
            }
        }
    })
}

fn build_ip_bucket_key(
    settings: &AppSettings,
    ip: RemoteIP,
    scope: RateLimitScope,
) -> Option<String> {
    if let Some(canon) = canonical_client_ip(ip) {
        let digest = blinded_prefix_hex(settings, "ip", &canon);
        return Some(format!("ip_hmac:{digest}:{}", scope.as_str()));
    }
    if settings.http_rate_limit.enforce_unresolved_ip {
        tracing::warn!(
            scope = scope.as_str(),
            "RemoteIP resolved to None; bucketing request under shared ip:unresolved bucket"
        );
        Some(format!("ip:unresolved:{}", scope.as_str()))
    } else {
        None
    }
}

fn build_email_bucket_key(settings: &AppSettings, email: &str, scope: RateLimitScope) -> String {
    let normalized = email.trim().to_ascii_lowercase();
    let digest = blinded_prefix_hex(settings, "email", &normalized);
    format!("email_hmac:{digest}:{}", scope.as_str())
}

fn build_user_bucket_key(user_id: i64, scope: RateLimitScope) -> String {
    format!("user:{user_id}:{}", scope.as_str())
}

fn build_group_bucket_key(group_pid: Uuid, scope: RateLimitScope) -> String {
    format!("group:{}:{}", group_pid.simple(), scope.as_str())
}

fn build_check_in_invalid_key(event_pid: Uuid, actor_id: i64) -> String {
    format!("checkin_invalid:{actor_id}:{}", event_pid.simple())
}

async fn consume_and_handle_rejection(
    ctx: &AppContext,
    bucket_key: &str,
    scope: RateLimitScope,
    settings: &HttpRateLimitSettings,
) -> Result<Option<Response>, AppError> {
    let rule = scope.rule(settings);
    let decision = RateLimitModel::check_and_consume(
        &ctx.db,
        bucket_key,
        rule.refill_per_second(),
        rule.burst_f64(),
        settings.bucket_ttl_seconds,
    )
    .await?;

    match decision {
        RateLimitDecision::Allowed { .. } => Ok(None),
        RateLimitDecision::Rejected {
            retry_after_seconds,
        } => Ok(Some(
            reject_with_metric(ctx, scope, retry_after_seconds).await?,
        )),
    }
}

async fn reject_with_metric(
    ctx: &AppContext,
    scope: RateLimitScope,
    retry_after_seconds: u64,
) -> Result<Response, AppError> {
    if let Err(err) = RateLimitModel::record_rejection_metric(&ctx.db, scope.as_str()).await {
        tracing::warn!(
            scope = scope.as_str(),
            error = %err,
            "failed to record http_rate_limit metric"
        );
    }
    tracing::info!(
        scope = scope.as_str(),
        retry_after_seconds,
        "http request rate limited"
    );
    crate::services::auth_metrics::record_rate_limited_scope(scope.as_str());
    Ok(RateLimitExceeded {
        scope,
        retry_after_seconds,
    }
    .into_response())
}

/// Check caller IP bucket (`auth_ip`), then per-target-email bucket across all IPs (`email_scope`).
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_auth_ip_and_email(
    ctx: &AppContext,
    ip: RemoteIP,
    email: &str,
    email_scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    check_scoped_ip_and_email(ctx, ip, email, RateLimitScope::AuthIp, email_scope).await
}

/// Check an explicit IP bucket `ip_scope`, then per-target-email bucket `email_scope`.
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_scoped_ip_and_email(
    ctx: &AppContext,
    ip: RemoteIP,
    email: &str,
    ip_scope: RateLimitScope,
    email_scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    if let Some(ip_key) = build_ip_bucket_key(&settings, ip, ip_scope) {
        if let Some(resp) =
            consume_and_handle_rejection(ctx, &ip_key, ip_scope, &settings.http_rate_limit).await?
        {
            return Ok(Some(resp));
        }
    }
    let email_key = build_email_bucket_key(&settings, email, email_scope);
    consume_and_handle_rejection(ctx, &email_key, email_scope, &settings.http_rate_limit).await
}

/// Check `auth_ip` (outer) then `auth_token_ip` (inner) for token redemption / MFA endpoints.
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_auth_ip_and_token(
    ctx: &AppContext,
    ip: RemoteIP,
) -> Result<Option<Response>, AppError> {
    check_scoped_ip_and_token(ctx, ip, RateLimitScope::AuthIp).await
}

/// Check an explicit outer IP bucket `ip_scope` then `auth_token_ip` (inner).
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_scoped_ip_and_token(
    ctx: &AppContext,
    ip: RemoteIP,
    ip_scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    for scope in [ip_scope, RateLimitScope::AuthTokenIp] {
        if let Some(ip_key) = build_ip_bucket_key(&settings, ip, scope) {
            if let Some(resp) =
                consume_and_handle_rejection(ctx, &ip_key, scope, &settings.http_rate_limit).await?
            {
                return Ok(Some(resp));
            }
        }
    }
    Ok(None)
}

/// Check a single IP-scoped rate limit (`UnsubscribeIp`, `CertificateVerifyIp`, etc.).
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_ip_scope(
    ctx: &AppContext,
    ip: RemoteIP,
    scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    let Some(ip_key) = build_ip_bucket_key(&settings, ip, scope) else {
        return Ok(None);
    };
    consume_and_handle_rejection(ctx, &ip_key, scope, &settings.http_rate_limit).await
}

/// Check an authenticated user-scoped rate limit (`SensitiveAccount`, `RegistrationsAndSubmissions`, etc.).
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_user_scope(
    ctx: &AppContext,
    user_id: i64,
    scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    let key = build_user_bucket_key(user_id, scope);
    consume_and_handle_rejection(ctx, &key, scope, &settings.http_rate_limit).await
}

/// Check a browser-group-scoped rate limit (`AccountSwitch`, `AccountGroupMutation`), keyed by
/// the group pid. Runs after `auth_ip` and group resolution (ADR-multi-account 3.5.2).
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn check_group_scope(
    ctx: &AppContext,
    group_pid: Uuid,
    scope: RateLimitScope,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    let key = build_group_bucket_key(group_pid, scope);
    consume_and_handle_rejection(ctx, &key, scope, &settings.http_rate_limit).await
}

/// Read-only gate before running the unlocked `API-71` credential check so already-throttled
/// callers are rejected immediately while valid ticket scans consume zero quota.
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn peek_check_in_invalid_gate(
    ctx: &AppContext,
    event_pid: Uuid,
    actor_id: i64,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    let rule = RateLimitScope::CheckInInvalid.rule(&settings.http_rate_limit);
    let key = build_check_in_invalid_key(event_pid, actor_id);
    match RateLimitModel::peek_bucket(&ctx.db, &key, rule.refill_per_second(), rule.burst_f64())
        .await?
    {
        RateLimitDecision::Allowed { .. } => Ok(None),
        RateLimitDecision::Rejected {
            retry_after_seconds,
        } => Ok(Some(
            reject_with_metric(ctx, RateLimitScope::CheckInInvalid, retry_after_seconds).await?,
        )),
    }
}

/// Consume 1 token from the caller+event invalid-credential bucket (`API-71`) after an unknown
/// or malformed ticket credential; returns `Some(429 Response)` if the burst is now exhausted.
///
/// # Errors
/// Propagates settings or PostgreSQL errors via [`AppError`].
pub async fn record_check_in_invalid(
    ctx: &AppContext,
    event_pid: Uuid,
    actor_id: i64,
) -> Result<Option<Response>, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.http_rate_limit.enabled {
        return Ok(None);
    }
    let key = build_check_in_invalid_key(event_pid, actor_id);
    consume_and_handle_rejection(
        ctx,
        &key,
        RateLimitScope::CheckInInvalid,
        &settings.http_rate_limit,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn canonical_client_ip_masks_ipv6_to_64_and_unwraps_v4_mapped() {
        assert_eq!(canonical_client_ip(RemoteIP::None), None);
        assert_eq!(
            canonical_client_ip(RemoteIP::Forwarded(IpAddr::V4(Ipv4Addr::new(
                203, 0, 113, 7
            )))),
            Some("v4:203.0.113.7".to_string())
        );
        assert_eq!(
            canonical_client_ip(RemoteIP::Socket(IpAddr::V6(Ipv6Addr::new(
                0x2001, 0x0db8, 0x1111, 0x2222, 0xdead, 0xbeef, 0xcafe, 0x1
            )))),
            Some("v6:2001:db8:1111:2222::/64".to_string())
        );
        assert_eq!(
            canonical_client_ip(RemoteIP::Forwarded(IpAddr::V6(Ipv6Addr::new(
                0x2001, 0x0db8, 0x1111, 0x2222, 0, 0, 0, 0x99
            )))),
            Some("v6:2001:db8:1111:2222::/64".to_string())
        );
        assert_eq!(
            canonical_client_ip(RemoteIP::Forwarded(IpAddr::V6(
                Ipv4Addr::new(198, 51, 100, 42).to_ipv6_mapped()
            ))),
            Some("v4:198.51.100.42".to_string())
        );
    }

    fn test_settings() -> AppSettings {
        serde_json::from_value(json!({
            "frontend_url": "http://localhost:3000",
            "mail": {"from": "x@localhost", "domain": "localhost"},
            "auth": {
                "login_max_failed_attempts": 5,
                "login_lockout_minutes": 15,
                "email_verification_ttl_hours": 24,
                "password_reset_ttl_minutes": 30,
                "email_resend_cooldown_seconds": 60,
                "auth_request_max_age_minutes": 60
            },
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100},
            "auth_session": {"csrf_secret": "test-only-csrf-secret-012345"},
            "notifications": {"unsubscribe_token_secret": "test-only-unsub-secret-012345"}
        }))
        .unwrap()
    }

    /// MA-T11-06 (part): the audit IP hash is 32 lowercase hex characters, never the address,
    /// and differs from the rate-limit digest of the same IP.
    #[test]
    fn ma_t11_06_blind_ip_for_audit_differs_from_the_rate_limit_digest() {
        let settings = test_settings();
        let ip = RemoteIP::Forwarded(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)));
        let audit = blind_ip_for_audit(&settings, ip).expect("resolved ip");
        assert_eq!(audit.len(), 32);
        assert!(audit
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert!(!audit.contains("203"));
        let rate_limit_digest =
            blinded_prefix_hex(&settings, "ip", &canonical_client_ip(ip).unwrap());
        assert_ne!(audit, rate_limit_digest);
        assert_eq!(blind_ip_for_audit(&settings, ip), Some(audit));
        assert_eq!(blind_ip_for_audit(&settings, RemoteIP::None), None);
    }

    #[test]
    fn group_bucket_keys_use_the_simple_group_pid_and_scope() {
        let pid = Uuid::from_u128(0x1234);
        assert_eq!(
            build_group_bucket_key(pid, RateLimitScope::AccountSwitch),
            format!("group:{}:account_switch", pid.simple())
        );
        assert_eq!(
            build_group_bucket_key(pid, RateLimitScope::AccountGroupMutation),
            format!("group:{}:account_group_mutation", pid.simple())
        );
    }

    #[test]
    fn blinded_keys_are_fixed_length_and_omit_raw_pii() {
        let settings = test_settings();

        let email_key = build_email_bucket_key(
            &settings,
            "  Sensitive.User@Example.COM ",
            RateLimitScope::AuthLoginEmail,
        );
        assert!(email_key.starts_with("email_hmac:"));
        assert!(email_key.ends_with(":auth_login_email"));
        assert!(!email_key.contains("Sensitive"));
        assert!(!email_key.contains("example.com"));
        assert!(email_key.len() <= crate::models::http_rate_limits::MAX_BUCKET_KEY_LEN);

        // Equivalent casing/whitespace produces identical digest.
        let email_key_2 = build_email_bucket_key(
            &settings,
            "sensitive.user@example.com",
            RateLimitScope::AuthLoginEmail,
        );
        assert_eq!(email_key, email_key_2);
    }
}
