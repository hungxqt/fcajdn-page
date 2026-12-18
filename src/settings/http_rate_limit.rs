//! Application-layer HTTP rate-limit settings (`settings.http_rate_limit`, Wave 4 Finding 28).

use serde::Deserialize;

use super::Secret;

pub const MIN_PRODUCTION_RATE_LIMIT_KEY_SECRET_LEN: usize = 32;
pub const MAX_BUCKET_PER_MINUTE: u32 = 100_000;
pub const MAX_BUCKET_BURST: u32 = 100_000;
pub const MIN_BUCKET_TTL_SECONDS: i64 = 60;
pub const MAX_BUCKET_TTL_SECONDS: i64 = 86_400;
pub const MIN_PURGE_BATCH_SIZE: usize = 1;
pub const MAX_PURGE_BATCH_SIZE: usize = 100_000;

/// Token-bucket parameters for a single named rate-limit scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct BucketRule {
    pub per_minute: u32,
    pub burst: u32,
}

impl BucketRule {
    #[must_use]
    pub const fn new(per_minute: u32, burst: u32) -> Self {
        Self { per_minute, burst }
    }

    #[must_use]
    pub fn refill_per_second(self) -> f64 {
        f64::from(self.per_minute) / 60.0
    }

    #[must_use]
    pub fn burst_f64(self) -> f64 {
        f64::from(self.burst)
    }

    /// Validate that `per_minute` and `burst` are within allowed operational bounds.
    ///
    /// # Errors
    /// Returns an error naming `settings.http_rate_limit.<scope>` when a value is out of range.
    pub fn validate(self, scope: &str) -> Result<(), String> {
        if !(1..=MAX_BUCKET_PER_MINUTE).contains(&self.per_minute) {
            return Err(format!(
                "settings.http_rate_limit.{scope}.per_minute must be between 1 and {MAX_BUCKET_PER_MINUTE}"
            ));
        }
        if !(1..=MAX_BUCKET_BURST).contains(&self.burst) {
            return Err(format!(
                "settings.http_rate_limit.{scope}.burst must be between 1 and {MAX_BUCKET_BURST}"
            ));
        }
        Ok(())
    }
}

const fn default_true() -> bool {
    true
}

const fn default_purge_batch_size() -> usize {
    10_000
}

const fn default_bucket_ttl_seconds() -> i64 {
    1_800
}

const fn default_auth_init_ip() -> BucketRule {
    BucketRule::new(300, 100)
}

const fn default_auth_ip() -> BucketRule {
    BucketRule::new(120, 60)
}

const fn default_auth_register_ip() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_auth_forgot_password_ip() -> BucketRule {
    BucketRule::new(20, 5)
}

const fn default_auth_email() -> BucketRule {
    BucketRule::new(5, 3)
}

const fn default_auth_token_ip() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_sensitive_account() -> BucketRule {
    BucketRule::new(5, 3)
}

const fn default_unsubscribe() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_certificate_verify() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_registrations_and_submissions() -> BucketRule {
    BucketRule::new(10, 5)
}

const fn default_feedback() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_check_in_invalid() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_live_reactions() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_oauth_start_ip() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_oauth_callback_ip() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_step_up_ip() -> BucketRule {
    BucketRule::new(20, 8)
}

const fn default_account_switch() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_account_group_mutation() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_lucky_draw_mutate() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_referral_code_mutate() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_rsvp_reconfirm_ip() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_event_photo_upload() -> BucketRule {
    BucketRule::new(4, 60)
}

const fn default_photo_takedown_create() -> BucketRule {
    BucketRule::new(1, 5)
}

const fn default_feedback_digest_export() -> BucketRule {
    BucketRule::new(15, 5)
}

const fn default_lab_checklist_toggle() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_directory_browse() -> BucketRule {
    BucketRule::new(30, 15)
}

const fn default_directory_consent() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_live_poll_vote() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_live_poll_read() -> BucketRule {
    BucketRule::new(1_200, 240)
}

const fn default_admin_prep_mutation() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_admin_sponsor_mutation() -> BucketRule {
    BucketRule::new(30, 10)
}

const fn default_sponsor_logo_upload() -> BucketRule {
    BucketRule::new(1, 5)
}

const fn default_kiosk_pin_verify() -> BucketRule {
    BucketRule::new(30, 15)
}

const fn default_kiosk_lookup() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_badge_export() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_chatops_mutation() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_public_calendar_feed_ip() -> BucketRule {
    BucketRule::new(120, 40)
}

const fn default_public_member_profile_ip() -> BucketRule {
    BucketRule::new(120, 40)
}

const fn default_public_impact_ip() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_chatops_test_ping() -> BucketRule {
    BucketRule::new(5, 2)
}

const fn default_volunteer_apply() -> BucketRule {
    BucketRule::new(1, 10)
}

const fn default_topic_bank_create() -> BucketRule {
    BucketRule::new(10, 5)
}

const fn default_topic_bank_mutate() -> BucketRule {
    BucketRule::new(20, 10)
}

const fn default_topic_bank_vote() -> BucketRule {
    BucketRule::new(30, 15)
}

const fn default_topic_bank_similar() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_public_slide_download_ip() -> BucketRule {
    BucketRule::new(30, 15)
}

const fn default_resource_track_ip() -> BucketRule {
    BucketRule::new(60, 20)
}

const fn default_resource_report() -> BucketRule {
    BucketRule::new(1, 10)
}

const fn default_event_recommendations_ip() -> BucketRule {
    BucketRule::new(60, 20)
}
/// Configuration for PostgreSQL-coordinated UNLOGGED HTTP token buckets (`http_rate_limits`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HttpRateLimitSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub enforce_unresolved_ip: bool,
    #[serde(default)]
    pub key_secret: Secret,
    #[serde(default = "default_purge_batch_size")]
    pub purge_batch_size: usize,
    #[serde(default = "default_bucket_ttl_seconds")]
    pub bucket_ttl_seconds: i64,
    #[serde(default = "default_auth_init_ip")]
    pub auth_init_ip: BucketRule,
    #[serde(default = "default_auth_ip")]
    pub auth_ip: BucketRule,
    #[serde(default = "default_auth_register_ip")]
    pub auth_register_ip: BucketRule,
    #[serde(default = "default_auth_forgot_password_ip")]
    pub auth_forgot_password_ip: BucketRule,
    #[serde(default = "default_auth_email")]
    pub auth_email: BucketRule,
    #[serde(default = "default_auth_token_ip")]
    pub auth_token_ip: BucketRule,
    #[serde(default = "default_sensitive_account")]
    pub sensitive_account: BucketRule,
    #[serde(default = "default_unsubscribe")]
    pub unsubscribe: BucketRule,
    #[serde(default = "default_certificate_verify")]
    pub certificate_verify: BucketRule,
    #[serde(default = "default_registrations_and_submissions")]
    pub registrations_and_submissions: BucketRule,
    #[serde(default = "default_feedback")]
    pub feedback: BucketRule,
    #[serde(default = "default_check_in_invalid")]
    pub check_in_invalid: BucketRule,
    #[serde(default = "default_live_reactions")]
    pub live_reactions: BucketRule,
    #[serde(default = "default_oauth_start_ip")]
    pub oauth_start_ip: BucketRule,
    #[serde(default = "default_oauth_callback_ip")]
    pub oauth_callback_ip: BucketRule,
    #[serde(default = "default_step_up_ip")]
    pub step_up_ip: BucketRule,
    /// Account switches per browser group (keyed by group pid).
    #[serde(default = "default_account_switch")]
    pub account_switch: BucketRule,
    /// Remove, Logout All Accounts and Regroup per browser group (keyed by group pid).
    #[serde(default = "default_account_group_mutation")]
    pub account_group_mutation: BucketRule,
    #[serde(default = "default_lucky_draw_mutate")]
    pub lucky_draw_mutate: BucketRule,
    #[serde(default = "default_referral_code_mutate")]
    pub referral_code_mutate: BucketRule,
    #[serde(default = "default_rsvp_reconfirm_ip")]
    pub rsvp_reconfirm_ip: BucketRule,
    #[serde(default = "default_event_photo_upload")]
    pub event_photo_upload: BucketRule,
    #[serde(default = "default_photo_takedown_create")]
    pub photo_takedown_create: BucketRule,
    #[serde(default = "default_feedback_digest_export")]
    pub feedback_digest_export: BucketRule,
    #[serde(default = "default_lab_checklist_toggle")]
    pub lab_checklist_toggle: BucketRule,
    #[serde(default = "default_directory_browse")]
    pub directory_browse: BucketRule,
    #[serde(default = "default_directory_consent")]
    pub directory_consent: BucketRule,
    #[serde(default = "default_live_poll_vote")]
    pub live_poll_vote: BucketRule,
    #[serde(default = "default_live_poll_read")]
    pub live_poll_read: BucketRule,
    #[serde(default = "default_admin_prep_mutation")]
    pub admin_prep_mutation: BucketRule,
    #[serde(default = "default_admin_sponsor_mutation")]
    pub admin_sponsor_mutation: BucketRule,
    #[serde(default = "default_sponsor_logo_upload")]
    pub sponsor_logo_upload: BucketRule,
    #[serde(default = "default_kiosk_pin_verify")]
    pub kiosk_pin_verify: BucketRule,
    #[serde(default = "default_kiosk_lookup")]
    pub kiosk_lookup: BucketRule,
    #[serde(default = "default_badge_export")]
    pub badge_export: BucketRule,
    #[serde(default = "default_chatops_mutation")]
    pub chatops_mutation: BucketRule,
    #[serde(default = "default_chatops_test_ping")]
    pub chatops_test_ping: BucketRule,
    #[serde(default = "default_volunteer_apply")]
    pub volunteer_apply: BucketRule,
    #[serde(default = "default_topic_bank_create")]
    pub topic_bank_create: BucketRule,
    #[serde(default = "default_topic_bank_mutate")]
    pub topic_bank_mutate: BucketRule,
    #[serde(default = "default_topic_bank_vote")]
    pub topic_bank_vote: BucketRule,
    #[serde(default = "default_topic_bank_similar")]
    pub topic_bank_similar: BucketRule,
    #[serde(default = "default_public_slide_download_ip")]
    pub public_slide_download_ip: BucketRule,
    #[serde(default = "default_resource_track_ip")]
    pub resource_track_ip: BucketRule,
    #[serde(default = "default_resource_report")]
    pub resource_report: BucketRule,
    #[serde(default = "default_public_calendar_feed_ip")]
    pub public_calendar_feed_ip: BucketRule,
    #[serde(default = "default_public_member_profile_ip")]
    pub public_member_profile_ip: BucketRule,
    #[serde(default = "default_public_impact_ip")]
    pub public_impact_ip: BucketRule,
    #[serde(default = "default_event_recommendations_ip")]
    pub event_recommendations_ip: BucketRule,
}

impl Default for HttpRateLimitSettings {
    fn default() -> Self {
        Self {
            enabled: default_true(),
            enforce_unresolved_ip: default_true(),
            key_secret: Secret::default(),
            purge_batch_size: default_purge_batch_size(),
            bucket_ttl_seconds: default_bucket_ttl_seconds(),
            auth_init_ip: default_auth_init_ip(),
            auth_ip: default_auth_ip(),
            auth_register_ip: default_auth_register_ip(),
            auth_forgot_password_ip: default_auth_forgot_password_ip(),
            auth_email: default_auth_email(),
            auth_token_ip: default_auth_token_ip(),
            sensitive_account: default_sensitive_account(),
            unsubscribe: default_unsubscribe(),
            certificate_verify: default_certificate_verify(),
            registrations_and_submissions: default_registrations_and_submissions(),
            feedback: default_feedback(),
            check_in_invalid: default_check_in_invalid(),
            live_reactions: default_live_reactions(),
            oauth_start_ip: default_oauth_start_ip(),
            oauth_callback_ip: default_oauth_callback_ip(),
            step_up_ip: default_step_up_ip(),
            account_switch: default_account_switch(),
            account_group_mutation: default_account_group_mutation(),
            lucky_draw_mutate: default_lucky_draw_mutate(),
            referral_code_mutate: default_referral_code_mutate(),
            rsvp_reconfirm_ip: default_rsvp_reconfirm_ip(),
            event_photo_upload: default_event_photo_upload(),
            photo_takedown_create: default_photo_takedown_create(),
            feedback_digest_export: default_feedback_digest_export(),
            lab_checklist_toggle: default_lab_checklist_toggle(),
            directory_browse: default_directory_browse(),
            directory_consent: default_directory_consent(),
            live_poll_vote: default_live_poll_vote(),
            live_poll_read: default_live_poll_read(),
            admin_prep_mutation: default_admin_prep_mutation(),
            admin_sponsor_mutation: default_admin_sponsor_mutation(),
            sponsor_logo_upload: default_sponsor_logo_upload(),
            kiosk_pin_verify: default_kiosk_pin_verify(),
            kiosk_lookup: default_kiosk_lookup(),
            badge_export: default_badge_export(),
            chatops_mutation: default_chatops_mutation(),
            chatops_test_ping: default_chatops_test_ping(),
            volunteer_apply: default_volunteer_apply(),
            topic_bank_create: default_topic_bank_create(),
            topic_bank_mutate: default_topic_bank_mutate(),
            topic_bank_vote: default_topic_bank_vote(),
            topic_bank_similar: default_topic_bank_similar(),
            public_slide_download_ip: default_public_slide_download_ip(),
            resource_track_ip: default_resource_track_ip(),
            resource_report: default_resource_report(),
            public_calendar_feed_ip: default_public_calendar_feed_ip(),
            public_member_profile_ip: default_public_member_profile_ip(),
            public_impact_ip: default_public_impact_ip(),
            event_recommendations_ip: default_event_recommendations_ip(),
        }
    }
}

impl HttpRateLimitSettings {
    /// Validate every field of `settings.http_rate_limit`.
    ///
    /// # Errors
    /// Returns a human-readable error naming `settings.http_rate_limit.<field>` on violation.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_PURGE_BATCH_SIZE..=MAX_PURGE_BATCH_SIZE).contains(&self.purge_batch_size) {
            return Err(format!(
                "settings.http_rate_limit.purge_batch_size must be between {MIN_PURGE_BATCH_SIZE} and {MAX_PURGE_BATCH_SIZE}"
            ));
        }
        if !(MIN_BUCKET_TTL_SECONDS..=MAX_BUCKET_TTL_SECONDS).contains(&self.bucket_ttl_seconds) {
            return Err(format!(
                "settings.http_rate_limit.bucket_ttl_seconds must be between {MIN_BUCKET_TTL_SECONDS} and {MAX_BUCKET_TTL_SECONDS}"
            ));
        }
        self.auth_init_ip.validate("auth_init_ip")?;
        self.auth_ip.validate("auth_ip")?;
        self.auth_register_ip.validate("auth_register_ip")?;
        self.auth_forgot_password_ip
            .validate("auth_forgot_password_ip")?;
        self.auth_email.validate("auth_email")?;
        self.auth_token_ip.validate("auth_token_ip")?;
        self.sensitive_account.validate("sensitive_account")?;
        self.unsubscribe.validate("unsubscribe")?;
        self.certificate_verify.validate("certificate_verify")?;
        self.registrations_and_submissions
            .validate("registrations_and_submissions")?;
        self.feedback.validate("feedback")?;
        self.check_in_invalid.validate("check_in_invalid")?;
        self.live_reactions.validate("live_reactions")?;
        self.oauth_start_ip.validate("oauth_start_ip")?;
        self.oauth_callback_ip.validate("oauth_callback_ip")?;
        self.step_up_ip.validate("step_up_ip")?;
        self.account_switch.validate("account_switch")?;
        self.account_group_mutation
            .validate("account_group_mutation")?;
        self.lucky_draw_mutate.validate("lucky_draw_mutate")?;
        self.referral_code_mutate.validate("referral_code_mutate")?;
        self.rsvp_reconfirm_ip.validate("rsvp_reconfirm_ip")?;
        self.event_photo_upload.validate("event_photo_upload")?;
        self.photo_takedown_create
            .validate("photo_takedown_create")?;
        self.feedback_digest_export
            .validate("feedback_digest_export")?;
        self.lab_checklist_toggle.validate("lab_checklist_toggle")?;
        self.directory_browse.validate("directory_browse")?;
        self.directory_consent.validate("directory_consent")?;
        self.live_poll_vote.validate("live_poll_vote")?;
        self.live_poll_read.validate("live_poll_read")?;
        self.admin_prep_mutation.validate("admin_prep_mutation")?;
        self.admin_sponsor_mutation
            .validate("admin_sponsor_mutation")?;
        self.sponsor_logo_upload.validate("sponsor_logo_upload")?;
        self.kiosk_pin_verify.validate("kiosk_pin_verify")?;
        self.kiosk_lookup.validate("kiosk_lookup")?;
        self.badge_export.validate("badge_export")?;
        self.chatops_mutation.validate("chatops_mutation")?;
        self.chatops_test_ping.validate("chatops_test_ping")?;
        self.volunteer_apply.validate("volunteer_apply")?;
        self.topic_bank_create.validate("topic_bank_create")?;
        self.topic_bank_mutate.validate("topic_bank_mutate")?;
        self.topic_bank_vote.validate("topic_bank_vote")?;
        self.topic_bank_similar.validate("topic_bank_similar")?;
        self.public_slide_download_ip
            .validate("public_slide_download_ip")?;
        self.resource_track_ip.validate("resource_track_ip")?;
        self.resource_report.validate("resource_report")?;
        self.public_calendar_feed_ip
            .validate("public_calendar_feed_ip")?;
        self.public_member_profile_ip
            .validate("public_member_profile_ip")?;
        self.public_impact_ip.validate("public_impact_ip")?;
        self.event_recommendations_ip
            .validate("event_recommendations_ip")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_rate_limit_settings_defaults_and_bounds() {
        let mut s = HttpRateLimitSettings::default();
        assert!(s.enabled);
        assert!(s.enforce_unresolved_ip);
        assert_eq!(s.auth_init_ip, BucketRule::new(300, 100));
        assert_eq!(s.auth_ip, BucketRule::new(120, 60));
        assert_eq!(s.auth_register_ip, BucketRule::new(30, 10));
        assert_eq!(s.auth_forgot_password_ip, BucketRule::new(20, 5));
        assert_eq!(s.auth_token_ip, BucketRule::new(60, 20));
        assert_eq!(s.auth_email, BucketRule::new(5, 3));
        assert_eq!(s.sensitive_account, BucketRule::new(5, 3));
        assert_eq!(s.lucky_draw_mutate, BucketRule::new(30, 10));
        assert_eq!(s.live_poll_vote, BucketRule::new(20, 10));
        assert_eq!(s.live_poll_read, BucketRule::new(1_200, 240));
        assert_eq!(s.admin_prep_mutation, BucketRule::new(60, 20));
        assert_eq!(s.public_slide_download_ip, BucketRule::new(30, 15));
        assert_eq!(s.resource_track_ip, BucketRule::new(60, 20));
        assert_eq!(s.resource_report, BucketRule::new(1, 10));
        assert_eq!(s.event_recommendations_ip, BucketRule::new(60, 20));
        assert!(s.validate().is_ok());

        s.purge_batch_size = 0;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.http_rate_limit.purge_batch_size"));
        s.purge_batch_size = 10_000;

        s.bucket_ttl_seconds = 59;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.http_rate_limit.bucket_ttl_seconds"));
        s.bucket_ttl_seconds = 1800;

        s.auth_email.burst = 0;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.http_rate_limit.auth_email.burst"));
        s.auth_email.burst = 3;

        s.auth_ip.per_minute = 0;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.http_rate_limit.auth_ip.per_minute"));
    }
}
