//! Application settings read from the `settings:` block of `config/<env>.yaml` (design 13.4).

use std::sync::Arc;

use loco_rs::{
    app::AppContext,
    config::{Config, StorageConfig},
    environment::Environment,
    Error, Result,
};
use serde::Deserialize;

use crate::models::{
    attendee_applications::{
        PROMOTION_OVERRIDE_REASON_MAX_LENGTH, REASON_MAX_LENGTH, REASON_MIN_LENGTH,
        REVIEW_NOTE_MAX_LENGTH,
    },
    events::CAPACITY_MAX,
    speaker_submission_files::MAX_DECLARED_SIZE_BYTES,
};

pub const MAX_APPLICATIONS_PER_EVENT_LIMIT: u64 = 20;

#[derive(Debug, Clone, Deserialize)]
pub struct AppSettings {
    pub frontend_url: String,
    pub mail: MailSettings,
    pub auth: AuthSettings,
    pub auth_email: AuthEmailSettings,
    #[serde(default)]
    pub notifications: NotificationSettings,
    #[serde(default)]
    pub submission_files: SubmissionFilesSettings,
    #[serde(default)]
    pub registration: RegistrationSettings,
    #[serde(default)]
    pub waitlist: WaitlistSettings,
    #[serde(default)]
    pub avatars: AvatarsSettings,
    #[serde(default)]
    pub event_banners: EventBannersSettings,
    #[serde(default)]
    pub account_verification: AccountVerificationSettings,
    #[serde(default)]
    pub feedback: FeedbackSettings,
    #[serde(default)]
    pub admin_manual_email: AdminManualEmailSettings,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MailSettings {
    pub from: String,
    pub domain: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthSettings {
    pub login_max_failed_attempts: i32,
    pub login_lockout_minutes: i64,
    pub email_verification_ttl_hours: i64,
    pub password_reset_ttl_minutes: i64,
    /// Compared with `*_requested_at`, not `*_sent_at`.
    pub email_resend_cooldown_seconds: i64,
    pub auth_request_max_age_minutes: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthEmailSettings {
    pub max_retries: u32,
    pub retry_backoff_seconds: u64,
    pub priority: i32,
}

/// A secret string. `Debug` never prints the value, so settings can be logged safely.
#[derive(Clone, Default, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret text. Use only to key a MAC.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Minimum length of `unsubscribe_token_secret` (bytes) in every environment: a sanity floor
/// that catches an empty or placeholder value in dev and test.
pub const MIN_UNSUBSCRIBE_SECRET_LEN: usize = 16;

/// Production minimum of `unsubscribe_token_secret` (bytes). The HMAC-SHA256 key should carry
/// at least 256 bits of entropy; `deploy/.env.prod.example` asks for the same (SEC-07).
pub const MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN: usize = 32;

/// Production minimum of the decoded `auth.jwt.secret` (design 11.2: 64 random bytes).
pub const MIN_PRODUCTION_JWT_SECRET_BYTES: usize = 64;

/// `settings.notifications` (design 13.4, 10.4.7). Defaults are the 13.4 values, except
/// `unsubscribe_token_secret`, which has none: an empty secret fails the boot.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    /// HMAC key of the unsubscribe links (design 10.6). Rotating it invalidates every link.
    pub unsubscribe_token_secret: Secret,
    pub outbox_max_attempts: i32,
    pub outbox_retry_base_seconds: u64,
    pub outbox_retry_max_seconds: u64,
    pub outbox_lease_seconds: u64,
    pub fanout_batch_size: i64,
    pub fanout_statement_timeout_seconds: u64,
    pub email_max_attempts: i32,
    pub email_retry_base_seconds: u64,
    pub email_retry_max_seconds: u64,
    pub email_claim_lease_seconds: u64,
    pub email_prepare_timeout_seconds: u64,
    /// Also used by `AuthEmailWorker`.
    pub send_timeout_seconds: u64,
    pub email_persist_margin_seconds: u64,
    pub rate_limit_max_wait_seconds: u64,
    pub rate_limit_defer_seconds: u64,
    pub requeue_after_seconds: u64,
    pub sweep_batch_size: i64,
    pub max_sends_per_second: u32,
    pub outbox_retention_days: i64,
    pub email_retention_days: i64,
    pub reminder_lead_hours: i32,
    pub reminder_min_lead_minutes: i32,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            unsubscribe_token_secret: Secret::default(),
            outbox_max_attempts: 6,
            outbox_retry_base_seconds: 60,
            outbox_retry_max_seconds: 1800,
            outbox_lease_seconds: 300,
            fanout_batch_size: 1000,
            fanout_statement_timeout_seconds: 60,
            email_max_attempts: 5,
            email_retry_base_seconds: 60,
            email_retry_max_seconds: 3600,
            email_claim_lease_seconds: 60,
            email_prepare_timeout_seconds: 10,
            send_timeout_seconds: 30,
            email_persist_margin_seconds: 30,
            rate_limit_max_wait_seconds: 5,
            rate_limit_defer_seconds: 30,
            requeue_after_seconds: 300,
            sweep_batch_size: 500,
            max_sends_per_second: 10,
            outbox_retention_days: 30,
            email_retention_days: 180,
            reminder_lead_hours: 24,
            reminder_min_lead_minutes: 60,
        }
    }
}

fn positive(key: &str, ok: bool) -> std::result::Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!(
            "settings.notifications.{key} must be greater than 0"
        ))
    }
}

impl NotificationSettings {
    /// Check the constraints of design 10.4.7 / 13.4 plus basic sanity (positive values).
    ///
    /// # Errors
    /// A message that contains `settings.notifications.<key>` of the offending key, so the boot
    /// failure names it.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.unsubscribe_token_secret.expose().len() < MIN_UNSUBSCRIBE_SECRET_LEN {
            return Err(format!(
                "settings.notifications.unsubscribe_token_secret must be set \
                 (at least {MIN_UNSUBSCRIBE_SECRET_LEN} characters)"
            ));
        }
        for (key, value) in [
            ("outbox_max_attempts", self.outbox_max_attempts),
            ("email_max_attempts", self.email_max_attempts),
        ] {
            if value < 1 {
                return Err(format!("settings.notifications.{key} must be at least 1"));
            }
        }
        positive(
            "outbox_retry_base_seconds",
            self.outbox_retry_base_seconds > 0,
        )?;
        positive(
            "email_retry_base_seconds",
            self.email_retry_base_seconds > 0,
        )?;
        positive("fanout_batch_size", self.fanout_batch_size > 0)?;
        positive("sweep_batch_size", self.sweep_batch_size > 0)?;
        positive(
            "fanout_statement_timeout_seconds",
            self.fanout_statement_timeout_seconds > 0,
        )?;
        positive(
            "email_prepare_timeout_seconds",
            self.email_prepare_timeout_seconds > 0,
        )?;
        positive("send_timeout_seconds", self.send_timeout_seconds > 0)?;
        positive("max_sends_per_second", self.max_sends_per_second > 0)?;
        positive("outbox_retention_days", self.outbox_retention_days > 0)?;
        positive("email_retention_days", self.email_retention_days > 0)?;
        if self.outbox_retry_max_seconds < self.outbox_retry_base_seconds {
            return Err(
                "settings.notifications.outbox_retry_max_seconds must be >= \
                        outbox_retry_base_seconds"
                    .to_string(),
            );
        }
        if self.email_retry_max_seconds < self.email_retry_base_seconds {
            return Err("settings.notifications.email_retry_max_seconds must be >= \
                        email_retry_base_seconds"
                .to_string());
        }
        if self.outbox_lease_seconds <= 2 * self.fanout_statement_timeout_seconds {
            return Err(format!(
                "settings.notifications.outbox_lease_seconds ({}) must be greater than \
                 2 x fanout_statement_timeout_seconds ({})",
                self.outbox_lease_seconds, self.fanout_statement_timeout_seconds
            ));
        }
        if self.email_claim_lease_seconds < self.email_prepare_timeout_seconds + 10 {
            return Err(format!(
                "settings.notifications.email_claim_lease_seconds ({}) must be at least \
                 email_prepare_timeout_seconds ({}) + 10",
                self.email_claim_lease_seconds, self.email_prepare_timeout_seconds
            ));
        }
        if self.email_persist_margin_seconds < 10 {
            return Err(
                "settings.notifications.email_persist_margin_seconds must be at least 10"
                    .to_string(),
            );
        }
        if self.rate_limit_max_wait_seconds > 10 {
            return Err(
                "settings.notifications.rate_limit_max_wait_seconds must be at most 10".to_string(),
            );
        }
        if !(1..=168).contains(&self.reminder_lead_hours) {
            return Err(
                "settings.notifications.reminder_lead_hours must be between 1 and 168".to_string(),
            );
        }
        if !(5..=1440).contains(&self.reminder_min_lead_minutes) {
            return Err(
                "settings.notifications.reminder_min_lead_minutes must be between 5 and 1440"
                    .to_string(),
            );
        }
        if self.reminder_min_lead_minutes >= self.reminder_lead_hours * 60 {
            return Err(
                "settings.notifications.reminder_min_lead_minutes must be less than \
                 reminder_lead_hours * 60"
                    .to_string(),
            );
        }
        Ok(())
    }
}

pub const EVENT_BANNER_MAX_BODY_BYTES_CAP: usize = 5_308_416;
pub const EVENT_BANNER_MAX_SIZE_BYTES_CAP: i64 = 5_242_880;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct EventBannersSettings {
    pub enabled: bool,
    pub max_size_bytes: i64,
    pub max_body_bytes: usize,
    pub min_width: u32,
    pub min_height: u32,
    pub max_dimension: u32,
    pub output_max_width: u32,
    pub output_max_height: u32,
    pub retired_grace_seconds: u64,
    pub cleanup_batch_size: i64,
}

impl Default for EventBannersSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_size_bytes: 5_242_880,
            max_body_bytes: 5_308_416,
            min_width: 320,
            min_height: 180,
            max_dimension: 4096,
            output_max_width: 1280,
            output_max_height: 720,
            retired_grace_seconds: 3600,
            cleanup_batch_size: 100,
        }
    }
}

impl EventBannersSettings {
    /// Validate `settings.event_banners` bounds.
    ///
    /// # Errors
    /// A message containing `settings.event_banners.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=EVENT_BANNER_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.event_banners.max_size_bytes must be between 1 and {EVENT_BANNER_MAX_SIZE_BYTES_CAP}"
            ));
        }
        let min_body = usize::try_from(self.max_size_bytes).unwrap_or(usize::MAX);
        if self.max_body_bytes < min_body || self.max_body_bytes > EVENT_BANNER_MAX_BODY_BYTES_CAP {
            return Err(format!(
                "settings.event_banners.max_body_bytes must be between {min_body} and {EVENT_BANNER_MAX_BODY_BYTES_CAP}"
            ));
        }
        if self.min_width == 0 {
            return Err("settings.event_banners.min_width must be greater than 0".to_string());
        }
        if self.min_height == 0 {
            return Err("settings.event_banners.min_height must be greater than 0".to_string());
        }
        if self.max_dimension > 8192 || self.max_dimension < self.min_width.max(self.min_height) {
            return Err(
                "settings.event_banners.max_dimension must be between max(min_width, min_height) and 8192"
                    .to_string(),
            );
        }
        if !(self.min_width..=self.max_dimension).contains(&self.output_max_width) {
            return Err(
                "settings.event_banners.output_max_width must be between min_width and max_dimension"
                    .to_string(),
            );
        }
        if !(self.min_height..=self.max_dimension).contains(&self.output_max_height) {
            return Err(
                "settings.event_banners.output_max_height must be between min_height and max_dimension"
                    .to_string(),
            );
        }
        if self.retired_grace_seconds == 0 {
            return Err(
                "settings.event_banners.retired_grace_seconds must be greater than 0".to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.event_banners.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        Ok(())
    }
}

/// `settings.submission_files` (design 13.4.1).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SubmissionFilesSettings {
    pub max_size_bytes: i64,
    pub allowed_kinds: Vec<String>,
    pub upload_url_ttl_seconds: u64,
    pub download_url_ttl_seconds: u64,
    pub pending_upload_grace_seconds: u64,
    pub max_upload_inits_per_hour: i64,
    pub ended_file_retention_days: i64,
    pub cleanup_batch_size: i64,
    pub missing_object_reported_as_not_found: bool,
    pub storage_public_origin: String,
}

impl Default for SubmissionFilesSettings {
    fn default() -> Self {
        Self {
            max_size_bytes: 26_214_400,
            allowed_kinds: vec!["pdf".to_string(), "pptx".to_string()],
            upload_url_ttl_seconds: 600,
            download_url_ttl_seconds: 300,
            pending_upload_grace_seconds: 3600,
            max_upload_inits_per_hour: 5,
            ended_file_retention_days: 30,
            cleanup_batch_size: 100,
            missing_object_reported_as_not_found: true,
            storage_public_origin: String::new(),
        }
    }
}

/// Parse an origin URL (`scheme://host[:port]`) with no path, query, fragment, or userinfo.
fn parse_origin(raw: &str) -> Option<(&str, &str, u16)> {
    let trimmed = raw.trim();
    let (scheme, authority, default_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        ("https", rest, 443)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        ("http", rest, 80)
    } else {
        return None;
    };
    if authority.is_empty()
        || authority.contains('/')
        || authority.contains('?')
        || authority.contains('#')
        || authority.contains('@')
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    parse_authority(authority, default_port).map(|(host, port)| (scheme, host, port))
}

fn parse_endpoint_host_port(raw: &str) -> Option<(&str, u16)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let (authority, default_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (rest, 443)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (rest, 80)
    } else {
        return None;
    };
    let authority = authority.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    parse_authority(authority, default_port)
}

fn parse_authority(authority: &str, default_port: u16) -> Option<(&str, u16)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        if after.is_empty() {
            return Some((host, default_port));
        }
        let port = after.strip_prefix(':')?.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        return Some((host, port));
    }
    if let Some((host, port_str)) = authority.split_once(':') {
        if host.is_empty() {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        Some((host, port))
    } else {
        Some((authority, default_port))
    }
}

impl SubmissionFilesSettings {
    /// Validate `settings.submission_files` ranges (design 13.4.1).
    ///
    /// # Errors
    /// A message containing `settings.submission_files.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=MAX_DECLARED_SIZE_BYTES).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.submission_files.max_size_bytes must be between 1 and {MAX_DECLARED_SIZE_BYTES}"
            ));
        }
        if self.allowed_kinds.is_empty() {
            return Err("settings.submission_files.allowed_kinds must not be empty".to_string());
        }
        let mut seen = Vec::with_capacity(self.allowed_kinds.len());
        for kind in &self.allowed_kinds {
            if !matches!(kind.as_str(), "pdf" | "pptx") {
                return Err(
                    "settings.submission_files.allowed_kinds may only contain 'pdf' and 'pptx'"
                        .to_string(),
                );
            }
            if seen.contains(&kind.as_str()) {
                return Err(
                    "settings.submission_files.allowed_kinds must not contain duplicates"
                        .to_string(),
                );
            }
            seen.push(kind.as_str());
        }
        if !(60..=3600).contains(&self.upload_url_ttl_seconds) {
            return Err(
                "settings.submission_files.upload_url_ttl_seconds must be between 60 and 3600"
                    .to_string(),
            );
        }
        if !(30..=900).contains(&self.download_url_ttl_seconds) {
            return Err(
                "settings.submission_files.download_url_ttl_seconds must be between 30 and 900"
                    .to_string(),
            );
        }
        if self.pending_upload_grace_seconds > 86_400 {
            return Err(
                "settings.submission_files.pending_upload_grace_seconds must be between 0 and 86400"
                    .to_string(),
            );
        }
        if !(1..=50).contains(&self.max_upload_inits_per_hour) {
            return Err(
                "settings.submission_files.max_upload_inits_per_hour must be between 1 and 50"
                    .to_string(),
            );
        }
        if !(1..=3650).contains(&self.ended_file_retention_days) {
            return Err(
                "settings.submission_files.ended_file_retention_days must be between 1 and 3650"
                    .to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.submission_files.cleanup_batch_size must be between 1 and 1000"
                    .to_string(),
            );
        }
        if !self.storage_public_origin.trim().is_empty()
            && parse_origin(&self.storage_public_origin).is_none()
        {
            return Err(
                "settings.submission_files.storage_public_origin must be an origin (scheme://host[:port]) without path"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// `settings.registration` (design 13.4.4).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RegistrationSettings {
    pub reason_min_length: usize,
    pub reason_max_length: usize,
    pub review_note_max_length: usize,
    pub max_applications_per_event: u64,
}

impl Default for RegistrationSettings {
    fn default() -> Self {
        Self {
            reason_min_length: REASON_MIN_LENGTH,
            reason_max_length: REASON_MAX_LENGTH,
            review_note_max_length: REVIEW_NOTE_MAX_LENGTH,
            max_applications_per_event: 5,
        }
    }
}

impl RegistrationSettings {
    /// Validate `settings.registration` ranges (design 13.4.4).
    ///
    /// Configuration may only narrow the database CHECK constraints
    /// (`REASON_MIN_LENGTH..=REASON_MAX_LENGTH`, `1..=REVIEW_NOTE_MAX_LENGTH`),
    /// and `max_applications_per_event` must stay within `1..=20`.
    ///
    /// # Errors
    /// A message containing `settings.registration.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if self.reason_min_length < REASON_MIN_LENGTH {
            return Err(format!(
                "settings.registration.reason_min_length must be at least {REASON_MIN_LENGTH}"
            ));
        }
        if self.reason_max_length > REASON_MAX_LENGTH {
            return Err(format!(
                "settings.registration.reason_max_length must be at most {REASON_MAX_LENGTH}"
            ));
        }
        if self.reason_min_length > self.reason_max_length {
            return Err(
                "settings.registration.reason_min_length must not exceed settings.registration.reason_max_length"
                    .to_string(),
            );
        }
        if !(1..=REVIEW_NOTE_MAX_LENGTH).contains(&self.review_note_max_length) {
            return Err(format!(
                "settings.registration.review_note_max_length must be between 1 and {REVIEW_NOTE_MAX_LENGTH}"
            ));
        }
        if !(1..=MAX_APPLICATIONS_PER_EVENT_LIMIT).contains(&self.max_applications_per_event) {
            return Err(format!(
                "settings.registration.max_applications_per_event must be between 1 and {MAX_APPLICATIONS_PER_EVENT_LIMIT}"
            ));
        }
        Ok(())
    }
}

/// Upper bound of `settings.waitlist.max_batch_promote` (design 13.4.4, v1.7).
pub const WAITLIST_MAX_BATCH_PROMOTE_LIMIT: u64 = 100;

/// `settings.waitlist` (design 13.4.4, 13.4.6, v1.7 + v1.10).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct WaitlistSettings {
    /// Upper bound of `count` of API-68 (`1..=100`).
    pub max_batch_promote: u64,
    /// Upper bound of `override_reason` of API-67 (`1..=500`).
    pub override_reason_max_length: usize,
    /// Maximum general `pending` entries allowed beyond `open_general_review_slots` (`0..=500`).
    pub max_over_capacity_pending_per_event: i64,
    /// Hard ceiling on total `eligible_general_pending_count` when manually promoting (`1..=2000`).
    pub max_outstanding_pending_per_event: i64,
    /// Age threshold in hours before a `pending` application is flagged `is_stalled` (`1..=720`).
    pub pending_review_threshold_hours: i64,
    /// Cooldown window in hours between `admin.stalled_pending_alert` outbox rows (`1..=168`).
    pub stalled_alert_cooldown_hours: i64,
    /// Global hard ceiling on physical venue capacity (`1..=100_000`).
    pub max_venue_capacity: i32,
    /// Maximum `registration_ids` per batch extra-slot grant (`API-86`, `1..=100`).
    pub max_batch_extra_slots: usize,
    /// Maximum events reconciled per `reconcile_waitlist` tick (`1..=500`).
    pub reconcile_batch_size: i64,
}

impl Default for WaitlistSettings {
    fn default() -> Self {
        Self {
            max_batch_promote: 50,
            override_reason_max_length: PROMOTION_OVERRIDE_REASON_MAX_LENGTH,
            max_over_capacity_pending_per_event: 50,
            max_outstanding_pending_per_event: 200,
            pending_review_threshold_hours: 48,
            stalled_alert_cooldown_hours: 24,
            max_venue_capacity: CAPACITY_MAX,
            max_batch_extra_slots: 50,
            reconcile_batch_size: 100,
        }
    }
}

impl WaitlistSettings {
    /// Effective physical venue ceiling: `min(global_max, coalesce(event_venue_limit, global_max))`.
    #[must_use]
    pub fn effective_venue_limit(&self, event_venue_limit: Option<i32>) -> i32 {
        event_venue_limit.map_or(self.max_venue_capacity, |limit| {
            limit.min(self.max_venue_capacity)
        })
    }

    /// Effective backlog cap for manual promotion (`API-67`/`API-68`).
    #[must_use]
    pub fn effective_pending_cap(&self, open_general_review_slots: i64) -> i64 {
        open_general_review_slots
            .max(0)
            .saturating_add(self.max_over_capacity_pending_per_event)
            .min(self.max_outstanding_pending_per_event)
    }

    /// Pending review threshold expressed in seconds (`pending_review_threshold_hours * 3600`).
    #[must_use]
    pub fn pending_review_threshold_seconds(&self) -> i64 {
        self.pending_review_threshold_hours
            .max(1)
            .saturating_mul(3600)
    }

    /// Validate `settings.waitlist` ranges.
    ///
    /// # Errors
    /// A message containing `settings.waitlist.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=WAITLIST_MAX_BATCH_PROMOTE_LIMIT).contains(&self.max_batch_promote) {
            return Err(format!(
                "settings.waitlist.max_batch_promote must be between 1 and {WAITLIST_MAX_BATCH_PROMOTE_LIMIT}"
            ));
        }
        if !(1..=PROMOTION_OVERRIDE_REASON_MAX_LENGTH).contains(&self.override_reason_max_length) {
            return Err(format!(
                "settings.waitlist.override_reason_max_length must be between 1 and {PROMOTION_OVERRIDE_REASON_MAX_LENGTH}"
            ));
        }
        if !(0..=500).contains(&self.max_over_capacity_pending_per_event) {
            return Err(
                "settings.waitlist.max_over_capacity_pending_per_event must be between 0 and 500"
                    .to_string(),
            );
        }
        if !(1..=2000).contains(&self.max_outstanding_pending_per_event)
            || self.max_outstanding_pending_per_event < self.max_over_capacity_pending_per_event
        {
            return Err(
                "settings.waitlist.max_outstanding_pending_per_event must be between 1 and 2000 \
                 and >= max_over_capacity_pending_per_event"
                    .to_string(),
            );
        }
        if !(1..=720).contains(&self.pending_review_threshold_hours) {
            return Err(
                "settings.waitlist.pending_review_threshold_hours must be between 1 and 720"
                    .to_string(),
            );
        }
        if !(1..=168).contains(&self.stalled_alert_cooldown_hours) {
            return Err(
                "settings.waitlist.stalled_alert_cooldown_hours must be between 1 and 168"
                    .to_string(),
            );
        }
        if !(1..=CAPACITY_MAX).contains(&self.max_venue_capacity) {
            return Err(format!(
                "settings.waitlist.max_venue_capacity must be between 1 and {CAPACITY_MAX}"
            ));
        }
        if !(1..=100).contains(&self.max_batch_extra_slots) {
            return Err(
                "settings.waitlist.max_batch_extra_slots must be between 1 and 100".to_string(),
            );
        }
        if !(1..=500).contains(&self.reconcile_batch_size) {
            return Err(
                "settings.waitlist.reconcile_batch_size must be between 1 and 500".to_string(),
            );
        }
        Ok(())
    }
}

pub const AVATAR_MAX_SIZE_BYTES_CAP: i64 = 2_097_152;
pub const AVATAR_MAX_BODY_BYTES_CAP: usize = 2_162_688;
pub const AVATAR_MIN_DIMENSION_FLOOR: u32 = 32;
pub const AVATAR_MAX_DIMENSION_CAP: u32 = 4096;
pub const AVATAR_MAX_PIXELS_CAP: u64 = 16_777_216;
pub const AVATAR_OUTPUT_MAX_DIMENSION_CAP: u32 = 512;
pub const AVATAR_DECODE_MEMORY_CAP: usize = 134_217_728;
pub const AVATAR_REQUEST_TIMEOUT_MS: u64 = 10_000;
pub const AVATAR_OBJECT_PREFIX: &str = "avatars/";

/// `settings.avatars` (design 13.6, 13.6.1).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AvatarsSettings {
    pub enabled: bool,
    pub max_size_bytes: i64,
    pub max_body_bytes: usize,
    pub min_dimension: u32,
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub output_max_dimension: u32,
    pub decode_memory_bytes: usize,
    pub decode_concurrency: usize,
    pub storage_timeout_seconds: u64,
    pub pending_ttl_seconds: u64,
    pub purge_grace_seconds: u64,
    pub handler_budget_ms: u64,
    pub max_uploads_per_hour: i64,
    pub cleanup_batch_size: i64,
    pub object_prefix: String,
}

impl Default for AvatarsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_size_bytes: AVATAR_MAX_SIZE_BYTES_CAP,
            max_body_bytes: AVATAR_MAX_BODY_BYTES_CAP,
            min_dimension: AVATAR_MIN_DIMENSION_FLOOR,
            max_dimension: AVATAR_MAX_DIMENSION_CAP,
            max_pixels: AVATAR_MAX_PIXELS_CAP,
            output_max_dimension: AVATAR_OUTPUT_MAX_DIMENSION_CAP,
            decode_memory_bytes: AVATAR_DECODE_MEMORY_CAP,
            decode_concurrency: 2,
            storage_timeout_seconds: 3,
            pending_ttl_seconds: 300,
            purge_grace_seconds: 3600,
            handler_budget_ms: 8000,
            max_uploads_per_hour: 10,
            cleanup_batch_size: 100,
            object_prefix: AVATAR_OBJECT_PREFIX.to_string(),
        }
    }
}

impl AvatarsSettings {
    /// Validate `settings.avatars` bounds and timing ordering (design 13.6, 13.6.1).
    ///
    /// # Errors
    /// A message containing `settings.avatars.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=AVATAR_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.avatars.max_size_bytes must be between 1 and {AVATAR_MAX_SIZE_BYTES_CAP}"
            ));
        }
        let min_body = usize::try_from(self.max_size_bytes).unwrap_or(usize::MAX);
        if self.max_body_bytes < min_body || self.max_body_bytes > AVATAR_MAX_BODY_BYTES_CAP {
            return Err(format!(
                "settings.avatars.max_body_bytes must be between {min_body} and {AVATAR_MAX_BODY_BYTES_CAP}"
            ));
        }
        if self.min_dimension < AVATAR_MIN_DIMENSION_FLOOR {
            return Err(format!(
                "settings.avatars.min_dimension must be at least {AVATAR_MIN_DIMENSION_FLOOR}"
            ));
        }
        if self.max_dimension > AVATAR_MAX_DIMENSION_CAP || self.max_dimension < self.min_dimension
        {
            return Err(format!(
                "settings.avatars.max_dimension must be between min_dimension and {AVATAR_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=AVATAR_MAX_PIXELS_CAP).contains(&self.max_pixels) {
            return Err(format!(
                "settings.avatars.max_pixels must be between 1 and {AVATAR_MAX_PIXELS_CAP}"
            ));
        }
        if !(1..=AVATAR_OUTPUT_MAX_DIMENSION_CAP).contains(&self.output_max_dimension) {
            return Err(format!(
                "settings.avatars.output_max_dimension must be between 1 and {AVATAR_OUTPUT_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=AVATAR_DECODE_MEMORY_CAP).contains(&self.decode_memory_bytes) {
            return Err(format!(
                "settings.avatars.decode_memory_bytes must be between 1 and {AVATAR_DECODE_MEMORY_CAP}"
            ));
        }
        if !(1..=16).contains(&self.decode_concurrency) {
            return Err("settings.avatars.decode_concurrency must be between 1 and 16".to_string());
        }
        if self.storage_timeout_seconds == 0 {
            return Err(
                "settings.avatars.storage_timeout_seconds must be greater than 0".to_string(),
            );
        }
        let req_timeout_secs = AVATAR_REQUEST_TIMEOUT_MS / 1000;
        if self.pending_ttl_seconds <= req_timeout_secs {
            return Err(format!(
                "settings.avatars.pending_ttl_seconds must be greater than {req_timeout_secs}"
            ));
        }
        if self.purge_grace_seconds <= self.pending_ttl_seconds {
            return Err(
                "settings.avatars.purge_grace_seconds must be greater than pending_ttl_seconds"
                    .to_string(),
            );
        }
        if self.handler_budget_ms == 0
            || self.handler_budget_ms >= AVATAR_REQUEST_TIMEOUT_MS
            || u128::from(self.storage_timeout_seconds) * 1000 >= u128::from(self.handler_budget_ms)
        {
            return Err(format!(
                "settings.avatars.handler_budget_ms must be between storage_timeout_seconds*1000+1 and {}",
                AVATAR_REQUEST_TIMEOUT_MS - 1
            ));
        }
        if !(1..=100).contains(&self.max_uploads_per_hour) {
            return Err(
                "settings.avatars.max_uploads_per_hour must be between 1 and 100".to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.avatars.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        if self.object_prefix != AVATAR_OBJECT_PREFIX {
            return Err(format!(
                "settings.avatars.object_prefix must be exactly '{AVATAR_OBJECT_PREFIX}'"
            ));
        }
        Ok(())
    }
}

/// `settings.account_verification` (design 13.6).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AccountVerificationSettings {
    pub manual_enabled: bool,
}

/// `settings.feedback` (design 13.4.5, Wave 1 Feature 5).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct FeedbackSettings {
    pub window_days: i64,
    pub event_comment_max_length: usize,
    pub session_comment_max_length: usize,
    pub min_responses_for_speaker_comments: i64,
    pub require_check_in_when_tracked: bool,
}

impl Default for FeedbackSettings {
    fn default() -> Self {
        Self {
            window_days: 30,
            event_comment_max_length: 2000,
            session_comment_max_length: 1000,
            min_responses_for_speaker_comments: 1,
            require_check_in_when_tracked: false,
        }
    }
}

impl FeedbackSettings {
    /// Validate `settings.feedback` ranges.
    ///
    /// # Errors
    /// A message containing `settings.feedback.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=365).contains(&self.window_days) {
            return Err("settings.feedback.window_days must be between 1 and 365".to_string());
        }
        if !(1..=2000).contains(&self.event_comment_max_length) {
            return Err(
                "settings.feedback.event_comment_max_length must be between 1 and 2000".to_string(),
            );
        }
        if !(1..=1000).contains(&self.session_comment_max_length) {
            return Err(
                "settings.feedback.session_comment_max_length must be between 1 and 1000"
                    .to_string(),
            );
        }
        if !(1..=20).contains(&self.min_responses_for_speaker_comments) {
            return Err(
                "settings.feedback.min_responses_for_speaker_comments must be between 1 and 20"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// `settings.admin_manual_email` (Wave 2 Finding 14).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AdminManualEmailSettings {
    pub enabled: bool,
    pub test_allow_any_recipient: bool,
    pub test_max_per_window: u32,
    pub test_window_seconds: u64,
}

impl Default for AdminManualEmailSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            test_allow_any_recipient: false,
            test_max_per_window: 10,
            test_window_seconds: 600,
        }
    }
}

impl AdminManualEmailSettings {
    /// Validate `settings.admin_manual_email` ranges.
    ///
    /// # Errors
    /// A message containing `settings.admin_manual_email.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=100).contains(&self.test_max_per_window) {
            return Err(
                "settings.admin_manual_email.test_max_per_window must be between 1 and 100"
                    .to_string(),
            );
        }
        if !(1..=86_400).contains(&self.test_window_seconds) {
            return Err(
                "settings.admin_manual_email.test_window_seconds must be between 1 and 86400"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// What is wrong with the production secrets and URLs (an empty list means all fine). The
/// messages never include the values.
#[must_use]
pub fn production_findings(
    jwt_secret: Option<&str>,
    unsubscribe_secret: &str,
    frontend_url: &str,
    cors_origins: &[String],
) -> Vec<&'static str> {
    use base64::{engine::general_purpose::STANDARD, Engine};

    let mut findings = Vec::new();
    match jwt_secret.map(|s| STANDARD.decode(s.trim())) {
        Some(Ok(bytes)) if bytes.len() >= MIN_PRODUCTION_JWT_SECRET_BYTES => {}
        Some(Ok(_)) => findings.push("JWT_SECRET decodes to fewer than 64 bytes"),
        Some(Err(_)) => findings.push("JWT_SECRET is not valid base64"),
        None => findings.push("JWT_SECRET is not configured"),
    }
    if unsubscribe_secret.len() < MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN {
        findings.push("UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes");
    }
    if !frontend_url.starts_with("https://") {
        findings.push("FRONTEND_URL does not start with https://");
    }
    if cors_origins.iter().any(|o| o.trim() == "*") {
        findings.push("a CORS allow-origin is the wildcard *");
    } else if cors_origins.iter().any(|o| !o.starts_with("https://")) {
        findings.push("a CORS allow-origin (FRONTEND_ORIGIN) does not start with https://");
    }
    findings
}

/// Check storage configuration and public origin for production (design 13.4.2).
#[must_use]
pub fn production_storage_findings(
    storage: &StorageConfig,
    public_origin: &str,
) -> Vec<&'static str> {
    let mut findings = Vec::new();
    match storage {
        StorageConfig::Aws(aws) => {
            if aws.bucket.trim().is_empty() {
                findings.push("STORAGE_BUCKET is empty");
            }
            if aws.region.trim().is_empty() {
                findings.push("STORAGE_REGION is empty");
            }
            if aws
                .access_key_id
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                findings.push("STORAGE_ACCESS_KEY_ID is not configured");
            }
            if aws
                .secret_access_key
                .as_deref()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                findings.push("STORAGE_SECRET_ACCESS_KEY is not configured");
            }
            let parsed_origin = parse_origin(public_origin);
            if parsed_origin.is_none_or(|(scheme, _, _)| scheme != "https") {
                findings.push("STORAGE_PUBLIC_ORIGIN must be an https:// origin without path");
            } else if let (Some((_, origin_host, origin_port)), Some(ep)) = (
                parsed_origin,
                aws.endpoint
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) {
                match parse_endpoint_host_port(ep) {
                    Some((ep_host, ep_port))
                        if origin_host.eq_ignore_ascii_case(ep_host) && origin_port == ep_port => {}
                    _ => {
                        findings.push("STORAGE_PUBLIC_ORIGIN does not match STORAGE_ENDPOINT host")
                    }
                }
            }
        }
        _ => findings.push("storage.kind must be Aws in production"),
    }
    findings
}

/// Refuse to boot in production on weak secrets or non-HTTPS URLs (design 11.2, 11.9, 11.12, 13.4.2).
/// Other environments are not checked.
///
/// # Errors
/// When `environment` is production and production findings are not empty.
pub fn enforce_production(
    environment: &Environment,
    config: &Config,
    settings: &AppSettings,
) -> Result<()> {
    if *environment != Environment::Production {
        return Ok(());
    }
    let cors_origins: Vec<String> = config
        .server
        .middlewares
        .cors
        .as_ref()
        .filter(|c| c.enable)
        .map(|c| c.allow_origins.clone())
        .unwrap_or_default();
    let mut findings = production_findings(
        config.get_jwt_config().ok().map(|j| j.secret.as_str()),
        settings.notifications.unsubscribe_token_secret.expose(),
        &settings.frontend_url,
        &cors_origins,
    );
    if config
        .server
        .middlewares
        .cors
        .as_ref()
        .is_some_and(|c| c.enable)
    {
        findings.push("server.middlewares.cors must be disabled in production");
    }
    if config
        .server
        .middlewares
        .static_assets
        .as_ref()
        .is_some_and(|s| s.enable)
        && config
            .server
            .middlewares
            .fallback
            .as_ref()
            .is_none_or(|f| f.enable)
    {
        findings.push("server.middlewares.fallback must be disabled when static is enabled");
    }
    findings.extend(production_storage_findings(
        &config.storage,
        &settings.submission_files.storage_public_origin,
    ));
    if findings.is_empty() {
        return Ok(());
    }
    Err(Error::string(&format!(
        "refusing to boot in production with weak settings: {}",
        findings.join("; ")
    )))
}

impl AppSettings {
    /// Deserialize `config.settings` and check all validated blocks (design 13.4).
    /// A missing block or key, or a violated constraint, is a boot error.
    ///
    /// # Errors
    /// Returns an error naming the offending key when the block does not deserialize or a
    /// constraint is violated.
    pub fn from_config(config: &Config) -> Result<Self> {
        let settings = config
            .settings::<Self>()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .notifications
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .submission_files
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .registration
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .waitlist
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .avatars
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .event_banners
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .feedback
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .admin_manual_email
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        Ok(settings)
    }

    /// Settings stored by `Hooks::after_context`, falling back to the config.
    ///
    /// # Errors
    /// Returns an error when the shared store is empty and the config is invalid.
    pub fn get(ctx: &AppContext) -> Result<Arc<Self>> {
        match ctx.shared_store.get::<Arc<Self>>() {
            Some(settings) => Ok(settings),
            None => Self::from_config(&ctx.config).map(Arc::new),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> serde_json::Value {
        serde_json::json!({
            "frontend_url": "http://localhost:3000",
            "mail": {"from": "Event Platform <no-reply@localhost>", "domain": "localhost"},
            "auth": {
                "login_max_failed_attempts": 5,
                "login_lockout_minutes": 15,
                "email_verification_ttl_hours": 24,
                "password_reset_ttl_minutes": 30,
                "email_resend_cooldown_seconds": 60,
                "auth_request_max_age_minutes": 60
            },
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100}
        })
    }

    #[test]
    fn deserializes_with_notification_default() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.auth.login_max_failed_attempts, 5);
        assert_eq!(s.auth_email.priority, 100);
        assert_eq!(s.notifications.send_timeout_seconds, 30);
        assert_eq!(s.notifications.outbox_retention_days, 30);
        assert_eq!(s.notifications.email_retention_days, 180);
        assert_eq!(s.notifications.reminder_lead_hours, 24);
        assert_eq!(s.notifications.reminder_min_lead_minutes, 60);
        assert_eq!(s.registration.reason_min_length, 10);
        assert_eq!(s.registration.reason_max_length, 1000);
        assert_eq!(s.registration.review_note_max_length, 1000);
        assert_eq!(s.registration.max_applications_per_event, 5);
        assert_eq!(s.waitlist.max_batch_promote, 50);
        assert_eq!(s.waitlist.override_reason_max_length, 500);
        assert_eq!(s.waitlist.max_venue_capacity, 100_000);
        assert_eq!(s.feedback.window_days, 30);
        assert!(!s.admin_manual_email.test_allow_any_recipient);
    }

    const GOOD_JWT: &str = "dGVzdC1vbmx5LWZha2Utand0LXNlY3JldC1mb3ItdW5pdC10ZXN0cy0wMTIzNDU2Nzg5LWFiY2RlZmdoaWprbG1ub3Bxcg==";
    const GOOD_UNSUB: &str = "test-only-fake-unsubscribe-secret-0123456789";
    const GOOD_URL: &str = "https://events.example.com";

    fn good_origins() -> Vec<String> {
        vec!["https://events.example.com".to_string()]
    }

    fn findings(
        jwt: Option<&str>,
        unsub: &str,
        url: &str,
        origins: &[String],
    ) -> Vec<&'static str> {
        production_findings(jwt, unsub, url, origins)
    }

    #[test]
    fn production_findings_accept_strong_settings() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        assert!(
            STANDARD.decode(GOOD_JWT).unwrap().len() >= 64,
            "fixture too short"
        );
        assert!(findings(Some(GOOD_JWT), GOOD_UNSUB, GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_a_short_jwt_secret() {
        let short = "c2hvcnQtc2VjcmV0LXNob3J0LXNlY3JldC1zaG9ydC1zZWNyZXQtc2hvcnQtc2U=";
        let f = findings(Some(short), GOOD_UNSUB, GOOD_URL, &good_origins());
        assert_eq!(f, vec!["JWT_SECRET decodes to fewer than 64 bytes"]);
        let f = findings(Some("not base64 !!"), GOOD_UNSUB, GOOD_URL, &good_origins());
        assert_eq!(f, vec!["JWT_SECRET is not valid base64"]);
        assert_eq!(
            findings(None, GOOD_UNSUB, GOOD_URL, &good_origins()).len(),
            1
        );
    }

    #[test]
    fn production_refuses_a_short_unsubscribe_secret() {
        let f = findings(Some(GOOD_JWT), &"x".repeat(31), GOOD_URL, &good_origins());
        assert_eq!(f, vec!["UNSUBSCRIBE_TOKEN_SECRET is shorter than 32 bytes"]);
        assert!(findings(Some(GOOD_JWT), &"x".repeat(32), GOOD_URL, &good_origins()).is_empty());
    }

    #[test]
    fn production_refuses_a_non_https_frontend_url() {
        let f = findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            "http://events.example.com",
            &good_origins(),
        );
        assert_eq!(f, vec!["FRONTEND_URL does not start with https://"]);
    }

    #[test]
    fn production_refuses_wildcard_and_non_https_cors_origins() {
        let f = findings(Some(GOOD_JWT), GOOD_UNSUB, GOOD_URL, &["*".to_string()]);
        assert_eq!(f, vec!["a CORS allow-origin is the wildcard *"]);
        let f = findings(
            Some(GOOD_JWT),
            GOOD_UNSUB,
            GOOD_URL,
            &["http://events.example.com".to_string()],
        );
        assert_eq!(
            f,
            vec!["a CORS allow-origin (FRONTEND_ORIGIN) does not start with https://"]
        );
    }

    #[test]
    fn findings_never_echo_the_values() {
        let f = findings(
            Some("c2VjcmV0LXZhbHVl"),
            "hunter2-secret",
            "http://leak.example.com",
            &["http://leak.example.com".to_string()],
        );
        assert_eq!(f.len(), 4);
        let all = f.join(" ");
        for needle in ["c2VjcmV0LXZhbHVl", "hunter2", "leak.example.com"] {
            assert!(!all.contains(needle), "{all}");
        }
    }

    #[test]
    #[serial_test::serial]
    fn weak_settings_are_refused_in_production_and_accepted_elsewhere() {
        let mut cfg = Environment::Test.load().expect("load test config");
        let settings = AppSettings::from_config(&cfg).expect("test settings");
        let err = enforce_production(&Environment::Production, &cfg, &settings)
            .expect_err("weak settings must be refused in production")
            .to_string();
        assert!(err.contains("refusing to boot in production"), "{err}");
        assert!(err.contains("FRONTEND_URL"), "{err}");
        assert!(!err.contains("localhost:3000"), "{err}");
        assert!(enforce_production(&Environment::Test, &cfg, &settings).is_ok());
        assert!(enforce_production(&Environment::Development, &cfg, &settings).is_ok());

        cfg.auth
            .as_mut()
            .and_then(|a| a.jwt.as_mut())
            .expect("test jwt config")
            .secret = GOOD_JWT.to_string();
        cfg.storage = StorageConfig::Aws(loco_rs::config::AwsStorageConfig {
            bucket: "event-platform-files".to_string(),
            region: "us-east-1".to_string(),
            endpoint: Some("https://storage.example.com".to_string()),
            access_key_id: Some("key-id".to_string()),
            secret_access_key: Some("secret-key".to_string()),
            session_token: None,
        });
        let mut strong = settings;
        strong.frontend_url = GOOD_URL.to_string();
        strong.notifications.unsubscribe_token_secret = Secret::new(GOOD_UNSUB);
        strong.submission_files.storage_public_origin = "https://storage.example.com".to_string();
        cfg.server.middlewares.cors = None;
        assert!(enforce_production(&Environment::Production, &cfg, &strong).is_ok());

        cfg.server.middlewares.cors = Some(loco_rs::controller::middleware::cors::Cors {
            enable: true,
            allow_origins: vec!["https://events.example.com".to_string()],
            ..Default::default()
        });
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("enabled cors must be refused in production")
            .to_string();
        assert!(err.contains("cors must be disabled"), "{err}");
        cfg.server.middlewares.cors = None;

        cfg.server.middlewares.static_assets = Some(
            loco_rs::controller::middleware::static_assets::StaticAssets {
                enable: true,
                ..Default::default()
            },
        );
        cfg.server.middlewares.fallback = None;
        let err = enforce_production(&Environment::Production, &cfg, &strong)
            .expect_err("fallback must be disabled when static is enabled")
            .to_string();
        assert!(err.contains("fallback must be disabled"), "{err}");
    }

    #[test]
    fn waitlist_settings_validation_and_helpers() {
        let def = WaitlistSettings::default();
        assert!(def.validate().is_ok());
        assert_eq!(def.effective_venue_limit(None), 100_000);
        assert_eq!(def.effective_venue_limit(Some(500)), 500);
        assert_eq!(def.effective_venue_limit(Some(200_000)), 100_000);
        assert_eq!(def.effective_pending_cap(0), 50);
        assert_eq!(def.effective_pending_cap(180), 200);
        assert_eq!(def.pending_review_threshold_seconds(), 48 * 3600);

        let reject = |edit: fn(&mut WaitlistSettings), key: &str| {
            let mut w = WaitlistSettings::default();
            edit(&mut w);
            let err = w.validate().expect_err("expected validation failure");
            assert!(err.contains(key), "missing {key} in: {err}");
        };
        reject(|w| w.max_batch_promote = 0, "max_batch_promote");
        reject(|w| w.max_batch_promote = 101, "max_batch_promote");
        reject(
            |w| w.override_reason_max_length = 0,
            "override_reason_max_length",
        );
        reject(
            |w| w.override_reason_max_length = 501,
            "override_reason_max_length",
        );
        reject(
            |w| w.max_over_capacity_pending_per_event = 501,
            "max_over_capacity_pending_per_event",
        );
        reject(
            |w| w.max_outstanding_pending_per_event = 10,
            "max_outstanding_pending_per_event",
        );
        reject(
            |w| w.pending_review_threshold_hours = 0,
            "pending_review_threshold_hours",
        );
        reject(
            |w| w.stalled_alert_cooldown_hours = 169,
            "stalled_alert_cooldown_hours",
        );
        reject(|w| w.max_venue_capacity = 0, "max_venue_capacity");
        reject(|w| w.max_batch_extra_slots = 101, "max_batch_extra_slots");
        reject(|w| w.reconcile_batch_size = 501, "reconcile_batch_size");
    }

    #[test]
    fn feedback_and_manual_email_and_reminder_validation() {
        assert!(FeedbackSettings::default().validate().is_ok());
        let f = FeedbackSettings {
            window_days: 0,
            ..FeedbackSettings::default()
        };
        assert!(f.validate().unwrap_err().contains("window_days"));

        assert!(AdminManualEmailSettings::default().validate().is_ok());
        let m = AdminManualEmailSettings {
            test_max_per_window: 0,
            ..AdminManualEmailSettings::default()
        };
        assert!(m.validate().unwrap_err().contains("test_max_per_window"));

        let mut n = NotificationSettings {
            unsubscribe_token_secret: Secret::new("a-test-secret-of-sufficient-length"),
            ..NotificationSettings::default()
        };
        assert!(n.validate().is_ok());
        n.reminder_min_lead_minutes = n.reminder_lead_hours * 60;
        assert!(n
            .validate()
            .unwrap_err()
            .contains("reminder_min_lead_minutes"));
    }
}
