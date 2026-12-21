//! Application settings read from the `settings:` block of `config/<env>.yaml` (design 13.4).

mod announcements;
mod auth_session;
mod chatops;
mod community_impact;
mod contributions;
mod http_rate_limit;
mod metrics;
mod notifications;
mod oauth;
mod participation;
mod production_guard;
mod realtime;
mod storage_assets;
mod theme;

use std::sync::Arc;

use loco_rs::{app::AppContext, config::Config, Error, Result};
use serde::Deserialize;

pub use announcements::AnnouncementSettings;
pub use auth_session::{
    canonical_origin_from_url, normalize_origin, AuthSessionSettings, CookieSameSite,
    DEFAULT_CSRF_COOKIE_NAME, DEFAULT_SESSION_COOKIE_NAME, MAX_SESSION_TTL_SECONDS,
    MIN_CSRF_SECRET_LEN, MIN_PRODUCTION_CSRF_SECRET_LEN,
};
pub use chatops::{
    decode_chatops_key_raw, ChatopsKeyParseError, ChatopsSettings, CHATOPS_KEY_BYTES,
    DEV_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER, TEST_CHATOPS_ENCRYPTION_KEY_PLACEHOLDER,
};
pub use community_impact::{
    CommunityImpactSettings, DEFAULT_COMMUNITY_IMPACT_CACHE_TTL_SECONDS,
    DEFAULT_MIN_PUBLIC_FEEDBACK_RESPONSES, DEFAULT_REPORTING_TIMEZONE,
    MAX_COMMUNITY_IMPACT_CACHE_TTL_SECONDS, MIN_COMMUNITY_IMPACT_CACHE_TTL_SECONDS,
};
pub use contributions::ContributionsSettings;
pub use http_rate_limit::{
    BucketRule, HttpRateLimitSettings, MAX_BUCKET_BURST, MAX_BUCKET_PER_MINUTE,
    MAX_BUCKET_TTL_SECONDS, MAX_PURGE_BATCH_SIZE, MIN_BUCKET_TTL_SECONDS,
    MIN_PRODUCTION_RATE_LIMIT_KEY_SECRET_LEN, MIN_PURGE_BATCH_SIZE,
};
pub use metrics::{
    MetricsSettings, MAX_BACKUP_MAX_AGE_HOURS, MAX_METRICS_CACHE_TTL_SECONDS,
    MIN_BACKUP_MAX_AGE_HOURS, MIN_PRODUCTION_METRICS_SCRAPE_TOKEN_LEN,
};
pub use notifications::{
    AdminManualEmailSettings, FeedbackSettings, NotificationSettings,
    MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN, MIN_UNSUBSCRIBE_SECRET_LEN,
};
pub use oauth::{
    is_google_authoritative_email_ownership, validate_safe_redirect_path, GoogleOAuthSettings,
    StepUpSettings, DEFAULT_MFA_PENDING_COOKIE_NAME, DEFAULT_OAUTH_BIND_COOKIE_NAME,
    DEFAULT_STEP_UP_COOKIE_NAME, GOOGLE_DISCOVERY_URL, GOOGLE_ISSUER_URL,
    TEST_OAUTH_CLIENT_SECRET_PLACEHOLDER, TEST_OAUTH_STATE_KEY_PLACEHOLDER,
};
pub use participation::{
    ParticipationSettings, RegistrationSettings, MAX_APPLICATIONS_PER_EVENT_LIMIT,
    REGISTRATION_MAX_BATCH_REVIEW_LIMIT, STALE_PENDING_HOURS_MAX, STALE_PENDING_HOURS_MIN,
};
pub use production_guard::{enforce_production, production_findings, production_storage_findings};
pub use realtime::RealtimeSettings;
pub use storage_assets::{
    AvatarsSettings, EventBannersSettings, EventPhotosSettings, SponsorLogosSettings,
    SubmissionFilesSettings, AVATAR_DECODE_MEMORY_CAP, AVATAR_MAX_BODY_BYTES_CAP,
    AVATAR_MAX_DIMENSION_CAP, AVATAR_MAX_PIXELS_CAP, AVATAR_MAX_SIZE_BYTES_CAP,
    AVATAR_MIN_DIMENSION_FLOOR, AVATAR_OBJECT_PREFIX, AVATAR_OUTPUT_MAX_DIMENSION_CAP,
    AVATAR_REQUEST_TIMEOUT_MS, CONTRIBUTION_EVIDENCE_OBJECT_PREFIX,
    EVENT_BANNER_MAX_BODY_BYTES_CAP, EVENT_BANNER_MAX_SIZE_BYTES_CAP,
    EVENT_PHOTO_DECODE_MEMORY_CAP, EVENT_PHOTO_MAX_BODY_BYTES_CAP, EVENT_PHOTO_MAX_DIMENSION_CAP,
    EVENT_PHOTO_MAX_PIXELS_CAP, EVENT_PHOTO_MAX_SIZE_BYTES_CAP, EVENT_PHOTO_OBJECT_PREFIX,
    SPONSOR_LOGO_DECODE_MEMORY_CAP, SPONSOR_LOGO_MAX_BODY_BYTES_CAP,
    SPONSOR_LOGO_MAX_DIMENSION_CAP, SPONSOR_LOGO_MAX_PIXELS_CAP, SPONSOR_LOGO_MAX_SIZE_BYTES_CAP,
    SPONSOR_LOGO_MIN_DIMENSION_FLOOR, SPONSOR_LOGO_OBJECT_PREFIX,
    SPONSOR_LOGO_OUTPUT_MAX_DIMENSION_CAP,
};
pub use theme::ThemeSettings;

#[derive(Debug, Clone, Deserialize)]
pub struct AppSettings {
    pub frontend_url: String,
    pub mail: MailSettings,
    pub auth: AuthSettings,
    pub auth_email: AuthEmailSettings,
    #[serde(default)]
    pub auth_session: AuthSessionSettings,
    #[serde(default)]
    pub notifications: NotificationSettings,
    #[serde(default)]
    pub submission_files: SubmissionFilesSettings,
    #[serde(default)]
    pub registration: RegistrationSettings,
    #[serde(default)]
    pub participation: ParticipationSettings,
    #[serde(default)]
    pub avatars: AvatarsSettings,
    #[serde(default)]
    pub event_banners: EventBannersSettings,
    #[serde(default)]
    pub event_photos: EventPhotosSettings,
    #[serde(default)]
    pub sponsor_logos: SponsorLogosSettings,
    #[serde(default)]
    pub account_verification: AccountVerificationSettings,
    #[serde(default)]
    pub feedback: FeedbackSettings,
    #[serde(default)]
    pub admin_manual_email: AdminManualEmailSettings,
    #[serde(default)]
    pub seo: SeoSettings,
    #[serde(default)]
    pub announcements: AnnouncementSettings,
    #[serde(default)]
    pub metrics: MetricsSettings,
    #[serde(default)]
    pub event_staff: EventStaffSettings,
    #[serde(default)]
    pub http_rate_limit: HttpRateLimitSettings,
    #[serde(default)]
    pub calendar_feeds: CalendarFeedSettings,
    #[serde(default)]
    pub live_interaction: LiveInteractionSettings,
    #[serde(default)]
    pub google_oauth: GoogleOAuthSettings,
    #[serde(default)]
    pub step_up: StepUpSettings,
    #[serde(default)]
    pub chatops: ChatopsSettings,
    #[serde(default)]
    pub community_impact: CommunityImpactSettings,
    #[serde(default)]
    pub realtime: RealtimeSettings,
    #[serde(default)]
    pub theme: ThemeSettings,
    #[serde(default)]
    pub contributions: ContributionsSettings,
}

const fn default_calendar_cache_ttl_seconds() -> u64 {
    300
}

const fn default_calendar_refresh_interval_minutes() -> u32 {
    60
}

const fn default_calendar_cancelled_retention_days() -> i64 {
    30
}

/// `settings.calendar_feeds` (Finding 36 + `P4-F07`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CalendarFeedSettings {
    #[serde(default = "default_calendar_cache_ttl_seconds")]
    pub cache_ttl_seconds: u64,
    #[serde(default = "default_calendar_refresh_interval_minutes")]
    pub refresh_interval_minutes: u32,
    #[serde(default = "default_calendar_cancelled_retention_days")]
    pub cancelled_retention_days: i64,
}

impl Default for CalendarFeedSettings {
    fn default() -> Self {
        Self {
            cache_ttl_seconds: default_calendar_cache_ttl_seconds(),
            refresh_interval_minutes: default_calendar_refresh_interval_minutes(),
            cancelled_retention_days: default_calendar_cancelled_retention_days(),
        }
    }
}

impl CalendarFeedSettings {
    /// Validate `settings.calendar_feeds`.
    ///
    /// # Errors
    /// Returns an error naming the invalid `settings.calendar_feeds.*` key when out of bounds.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(10..=86_400).contains(&self.cache_ttl_seconds) {
            return Err(
                "settings.calendar_feeds.cache_ttl_seconds must be between 10 and 86400"
                    .to_string(),
            );
        }
        if !(15..=1440).contains(&self.refresh_interval_minutes) {
            return Err(
                "settings.calendar_feeds.refresh_interval_minutes must be between 15 and 1440"
                    .to_string(),
            );
        }
        if !(7..=90).contains(&self.cancelled_retention_days) {
            return Err(
                "settings.calendar_feeds.cancelled_retention_days must be between 7 and 90"
                    .to_string(),
            );
        }
        Ok(())
    }
}

const fn default_qa_max_per_event_user() -> usize {
    20
}

const fn default_presence_ttl_seconds() -> i64 {
    90
}

const fn default_venue_map_max_zones() -> usize {
    40
}

/// `settings.live_interaction` (Q&A, reactions, presence, venue maps).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct LiveInteractionSettings {
    #[serde(default = "default_qa_max_per_event_user")]
    pub qa_max_per_event_user: usize,
    #[serde(default = "default_presence_ttl_seconds")]
    pub presence_ttl_seconds: i64,
    #[serde(default = "default_venue_map_max_zones")]
    pub venue_map_max_zones: usize,
}

impl Default for LiveInteractionSettings {
    fn default() -> Self {
        Self {
            qa_max_per_event_user: default_qa_max_per_event_user(),
            presence_ttl_seconds: default_presence_ttl_seconds(),
            venue_map_max_zones: default_venue_map_max_zones(),
        }
    }
}

impl LiveInteractionSettings {
    /// Validate `settings.live_interaction`.
    ///
    /// # Errors
    /// Returns an error naming the offending field when out of range.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=200).contains(&self.qa_max_per_event_user) {
            return Err(
                "settings.live_interaction.qa_max_per_event_user must be between 1 and 200"
                    .to_string(),
            );
        }
        if !(10..=600).contains(&self.presence_ttl_seconds) {
            return Err(
                "settings.live_interaction.presence_ttl_seconds must be between 10 and 600"
                    .to_string(),
            );
        }
        if !(1..=200).contains(&self.venue_map_max_zones) {
            return Err(
                "settings.live_interaction.venue_map_max_zones must be between 1 and 200"
                    .to_string(),
            );
        }
        Ok(())
    }
}

pub const DEFAULT_MAX_ACTIVE_EVENT_STAFF: usize = 50;
pub const MAX_ACTIVE_EVENT_STAFF_LIMIT: usize = 200;

const fn default_max_active_per_event() -> usize {
    DEFAULT_MAX_ACTIVE_EVENT_STAFF
}

/// `settings.event_staff` (Wave 4 Finding 23).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct EventStaffSettings {
    #[serde(default = "default_max_active_per_event")]
    pub max_active_per_event: usize,
}

impl Default for EventStaffSettings {
    fn default() -> Self {
        Self {
            max_active_per_event: DEFAULT_MAX_ACTIVE_EVENT_STAFF,
        }
    }
}

impl EventStaffSettings {
    /// Validate `settings.event_staff` constraints (`1..=200`).
    ///
    /// # Errors
    /// Returns an error naming `settings.event_staff.max_active_per_event` when out of range.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=MAX_ACTIVE_EVENT_STAFF_LIMIT).contains(&self.max_active_per_event) {
            return Err(format!(
                "settings.event_staff.max_active_per_event must be between 1 and {MAX_ACTIVE_EVENT_STAFF_LIMIT}"
            ));
        }
        Ok(())
    }
}

/// `settings.seo` (Wave 3 Finding 17 §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SeoSettings {
    pub site_name: String,
    pub default_title: String,
    pub default_description: String,
    pub sitemap_max_events: usize,
}

impl Default for SeoSettings {
    fn default() -> Self {
        Self {
            site_name: "FCAJ Da Nang".to_string(),
            default_title: "FCAJ Da Nang".to_string(),
            default_description:
                "Events, registration, and tickets for AWS First Cloud AI Journey Da Nang."
                    .to_string(),
            sitemap_max_events: 1000,
        }
    }
}

impl SeoSettings {
    /// Validate `settings.seo` constraints (Finding 17 §2.2).
    ///
    /// # Errors
    /// Returns an error naming `settings.seo.<key>` when a constraint is violated.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let site_name = self.site_name.trim();
        if site_name.is_empty()
            || site_name.chars().count() > 80
            || self.site_name.chars().any(|c| c.is_ascii_control())
        {
            return Err(
                "settings.seo.site_name must be non-empty, <= 80 chars, and contain no control characters"
                    .to_string(),
            );
        }

        let default_title = self.default_title.trim();
        if default_title.is_empty()
            || default_title.chars().count() > 120
            || self.default_title.chars().any(|c| c.is_ascii_control())
        {
            return Err(
                "settings.seo.default_title must be non-empty, <= 120 chars, and contain no control characters"
                    .to_string(),
            );
        }

        let default_description = self.default_description.trim();
        if default_description.is_empty()
            || default_description.chars().count() > 200
            || self
                .default_description
                .chars()
                .any(|c| c.is_ascii_control())
        {
            return Err(
                "settings.seo.default_description must be non-empty, <= 200 chars, and contain no control characters"
                    .to_string(),
            );
        }

        if !(1..=10_000).contains(&self.sitemap_max_events) {
            return Err("settings.seo.sitemap_max_events must be between 1 and 10000".to_string());
        }

        Ok(())
    }
}

pub const MIN_WEBHOOK_REPLAY_WINDOW_SECONDS: i64 = 30;
pub const MAX_WEBHOOK_REPLAY_WINDOW_SECONDS: i64 = 3600;
pub const MIN_PRODUCTION_WEBHOOK_SECRET_LEN: usize = 32;

const fn default_webhook_replay_window_seconds() -> i64 {
    300
}

#[derive(Debug, Clone, Deserialize)]
pub struct MailSettings {
    pub from: String,
    pub domain: String,
    #[serde(default)]
    pub webhook_enabled: bool,
    #[serde(default)]
    pub webhook_secret: Secret,
    #[serde(default = "default_webhook_replay_window_seconds")]
    pub webhook_replay_window_seconds: i64,
    /// Where mails send people with questions (`CONTACT_URL`), the FCAJ Facebook group by default.
    #[serde(default = "default_contact_url")]
    pub contact_url: String,
}

fn default_contact_url() -> String {
    "https://www.facebook.com/groups/1829595901579920".to_string()
}

impl MailSettings {
    /// Validate mail and webhook settings at boot.
    ///
    /// # Errors
    /// Returns a diagnostic naming `settings.mail.*` when out of bounds.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(MIN_WEBHOOK_REPLAY_WINDOW_SECONDS..=MAX_WEBHOOK_REPLAY_WINDOW_SECONDS)
            .contains(&self.webhook_replay_window_seconds)
        {
            return Err(format!(
                "settings.mail.webhook_replay_window_seconds must be between \
                 {MIN_WEBHOOK_REPLAY_WINDOW_SECONDS} and {MAX_WEBHOOK_REPLAY_WINDOW_SECONDS}"
            ));
        }
        Ok(())
    }
}

pub const MFA_KEY_BYTES: usize = 32;
pub const DEV_MFA_ENCRYPTION_KEY_PLACEHOLDER: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
pub const TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER: &str =
    "ZmVkY2JhOTg3NjU0MzIxMGZlZGNiYTk4NzY1NDMyMTA=";

fn default_mfa_issuer() -> String {
    "EventHub".to_string()
}

const fn default_mfa_challenge_ttl_seconds() -> i64 {
    300
}

const fn default_mfa_setup_ttl_minutes() -> i64 {
    30
}

const fn default_unverified_reclaim_after_minutes() -> i64 {
    1440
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
    /// Base64-encoded 32-byte (256-bit) AES-256-GCM key for encrypting TOTP secrets at rest.
    #[serde(default)]
    pub mfa_encryption_key: Secret,
    /// Issuer label in `otpauth://` URIs (1..=64 printable ASCII chars without `:`).
    #[serde(default = "default_mfa_issuer")]
    pub mfa_issuer: String,
    /// Step-2 login challenge TTL in seconds (60..=900, default 300).
    #[serde(default = "default_mfa_challenge_ttl_seconds")]
    pub mfa_challenge_ttl_seconds: i64,
    /// Pending TOTP setup secret TTL in minutes before confirmation is refused (5..=120, default 30).
    #[serde(default = "default_mfa_setup_ttl_minutes")]
    pub mfa_setup_ttl_minutes: i64,
    /// `SEC-18`: Minutes after which an unverified, unused signup record can be reclaimed (default 1440 = 24h).
    #[serde(default = "default_unverified_reclaim_after_minutes")]
    pub unverified_reclaim_after_minutes: i64,
}

impl AuthSettings {
    /// Decode `mfa_encryption_key` from standard base64 into an exact 32-byte key.
    ///
    /// # Errors
    /// Returns a message naming `settings.auth.mfa_encryption_key` without leaking key material.
    pub fn mfa_encryption_key_bytes(&self) -> std::result::Result<[u8; MFA_KEY_BYTES], String> {
        use base64::{engine::general_purpose::STANDARD, Engine};

        let mut decoded = STANDARD
            .decode(self.mfa_encryption_key.expose().trim())
            .map_err(|_| {
                "settings.auth.mfa_encryption_key must be valid base64 decoding to 32 bytes"
                    .to_string()
            })?;
        if decoded.len() != MFA_KEY_BYTES {
            wipe_bytes(&mut decoded);
            return Err(
                "settings.auth.mfa_encryption_key must be valid base64 decoding to 32 bytes"
                    .to_string(),
            );
        }
        let mut out = [0u8; MFA_KEY_BYTES];
        out.copy_from_slice(&decoded);
        wipe_bytes(&mut decoded);
        Ok(out)
    }

    /// Validate auth & MFA settings ranges and key format.
    ///
    /// # Errors
    /// Returns a message naming `settings.auth.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let mut key = self.mfa_encryption_key_bytes()?;
        wipe_bytes(&mut key);
        let issuer = self.mfa_issuer.trim();
        if issuer.is_empty()
            || issuer.len() > 64
            || !issuer.chars().all(|c| (' '..='~').contains(&c) && c != ':')
        {
            return Err(
                "settings.auth.mfa_issuer must be 1..=64 printable ASCII characters without ':'"
                    .to_string(),
            );
        }
        if !(60..=900).contains(&self.mfa_challenge_ttl_seconds) {
            return Err(
                "settings.auth.mfa_challenge_ttl_seconds must be between 60 and 900".to_string(),
            );
        }
        if !(5..=120).contains(&self.mfa_setup_ttl_minutes) {
            return Err(
                "settings.auth.mfa_setup_ttl_minutes must be between 5 and 120".to_string(),
            );
        }
        if !(1..=43_200).contains(&self.unverified_reclaim_after_minutes) {
            return Err(
                "settings.auth.unverified_reclaim_after_minutes must be between 1 and 43200"
                    .to_string(),
            );
        }
        Ok(())
    }
}

pub(crate) fn wipe_bytes(buf: &mut [u8]) {
    for b in buf {
        // SAFETY: `b` is a valid, aligned, mutable reference within `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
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

/// `settings.account_verification` (design 13.6).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct AccountVerificationSettings {
    pub manual_enabled: bool,
}

pub(super) fn positive(key: &str, ok: bool) -> std::result::Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!(
            "settings.notifications.{key} must be greater than 0"
        ))
    }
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
            .mail
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .auth
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .auth_session
            .validate()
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
            .participation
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
            .event_photos
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .sponsor_logos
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
        settings
            .seo
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .announcements
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .metrics
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .event_staff
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .http_rate_limit
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .calendar_feeds
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .live_interaction
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .google_oauth
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .step_up
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .chatops
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .community_impact
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .realtime
            .validate()
            .map_err(|e| Error::Message(format!("invalid `settings:` block in config: {e}")))?;
        settings
            .contributions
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
            "auth_email": {"max_retries": 3, "retry_backoff_seconds": 30, "priority": 100},
            "auth_session": {
                "csrf_secret": "test-only-csrf-secret-012345"
            }
        })
    }

    #[test]
    fn deserializes_with_notification_default() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.auth.login_max_failed_attempts, 5);
        assert_eq!(s.auth_email.priority, 100);
        assert_eq!(s.notifications.send_timeout_seconds, 30);
        assert_eq!(s.notifications.smtp_burst, 1);
        assert_eq!(s.notifications.outbox_retention_days, 30);
        assert_eq!(s.notifications.email_retention_days, 180);
        assert_eq!(s.notifications.reminder_lead_hours, 24);
        assert_eq!(s.notifications.reminder_min_lead_minutes, 60);
        assert_eq!(s.registration.reason_min_length, 10);
        assert_eq!(s.registration.reason_max_length, 1000);
        assert_eq!(s.registration.review_note_max_length, 1000);
        assert_eq!(s.registration.max_applications_per_event, 5);
        assert_eq!(s.participation.pending_review_threshold_hours, 48);
        assert_eq!(s.participation.max_venue_capacity, 100_000);
        assert_eq!(s.feedback.window_days, 30);
        assert!(!s.admin_manual_email.test_allow_any_recipient);
        assert_eq!(s.seo.site_name, "FCAJ Da Nang");
        assert_eq!(s.seo.sitemap_max_events, 1000);
        assert!(s.seo.validate().is_ok());
        assert_eq!(s.auth.mfa_issuer, "EventHub");
        assert_eq!(s.auth.mfa_challenge_ttl_seconds, 300);
        assert_eq!(s.auth.mfa_setup_ttl_minutes, 30);
        assert!(s.announcements.enabled);
        assert_eq!(s.announcements.max_per_event_24h, 3);
        assert_eq!(s.announcements.min_interval_seconds, 300);
    }

    #[test]
    fn seo_settings_validate_invariants() {
        let valid = SeoSettings::default();
        assert!(valid.validate().is_ok());

        for bad in [
            SeoSettings {
                site_name: "   ".to_string(),
                ..valid.clone()
            },
            SeoSettings {
                site_name: "a".repeat(81),
                ..valid.clone()
            },
            SeoSettings {
                site_name: "FCAJ\nSharing".to_string(),
                ..valid.clone()
            },
            SeoSettings {
                default_title: String::new(),
                ..valid.clone()
            },
            SeoSettings {
                default_title: "t".repeat(121),
                ..valid.clone()
            },
            SeoSettings {
                default_title: "Title\u{0007}".to_string(),
                ..valid.clone()
            },
            SeoSettings {
                default_description: " ".to_string(),
                ..valid.clone()
            },
            SeoSettings {
                default_description: "d".repeat(201),
                ..valid.clone()
            },
            SeoSettings {
                default_description: "Desc\r\nLine2".to_string(),
                ..valid.clone()
            },
            SeoSettings {
                sitemap_max_events: 0,
                ..valid.clone()
            },
            SeoSettings {
                sitemap_max_events: 10_001,
                ..valid
            },
        ] {
            assert!(bad.validate().is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn auth_settings_validate_mfa_fields() {
        let mut s: AppSettings = serde_json::from_value(full()).unwrap();
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_encryption_key"));

        s.auth.mfa_encryption_key = Secret::new("not-valid-base64!!!");
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_encryption_key"));

        s.auth.mfa_encryption_key = Secret::new("c2hvcnQ=");
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_encryption_key"));

        s.auth.mfa_encryption_key = Secret::new(TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER);
        assert!(s.auth.validate().is_ok());
        assert_eq!(
            s.auth.mfa_encryption_key_bytes().unwrap(),
            *b"fedcba9876543210fedcba9876543210"
        );

        s.auth.mfa_issuer = "Bad:Issuer".to_string();
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_issuer"));
        s.auth.mfa_issuer = "EventHub".to_string();

        s.auth.mfa_challenge_ttl_seconds = 59;
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_challenge_ttl_seconds"));
        s.auth.mfa_challenge_ttl_seconds = 300;

        s.auth.mfa_setup_ttl_minutes = 121;
        assert!(s
            .auth
            .validate()
            .unwrap_err()
            .contains("settings.auth.mfa_setup_ttl_minutes"));
    }

    #[test]
    fn event_staff_settings_default_and_validate() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.event_staff.max_active_per_event, 50);
        assert!(s.event_staff.validate().is_ok());
        assert!(EventStaffSettings {
            max_active_per_event: 0
        }
        .validate()
        .is_err());
        assert!(EventStaffSettings {
            max_active_per_event: 201
        }
        .validate()
        .is_err());
    }

    #[test]
    fn calendar_feed_settings_default_and_validate() {
        let s: AppSettings = serde_json::from_value(full()).unwrap();
        assert_eq!(s.calendar_feeds.cache_ttl_seconds, 300);
        assert_eq!(s.calendar_feeds.refresh_interval_minutes, 60);
        assert_eq!(s.calendar_feeds.cancelled_retention_days, 30);
        assert!(s.calendar_feeds.validate().is_ok());

        let bad_refresh = CalendarFeedSettings {
            refresh_interval_minutes: 14,
            ..CalendarFeedSettings::default()
        };
        assert!(bad_refresh
            .validate()
            .unwrap_err()
            .contains("settings.calendar_feeds.refresh_interval_minutes"));

        let bad_retention = CalendarFeedSettings {
            cancelled_retention_days: 91,
            ..CalendarFeedSettings::default()
        };
        assert!(bad_retention
            .validate()
            .unwrap_err()
            .contains("settings.calendar_feeds.cancelled_retention_days"));
    }
}
