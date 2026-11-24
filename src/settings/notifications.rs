use serde::Deserialize;

use super::{positive, Secret};

/// Minimum length of `unsubscribe_token_secret` (bytes) in every environment: a sanity floor
/// that catches an empty or placeholder value in dev and test.
pub const MIN_UNSUBSCRIBE_SECRET_LEN: usize = 16;

/// Production minimum of `unsubscribe_token_secret` (bytes). The HMAC-SHA256 key should carry
/// at least 256 bits of entropy; `deploy/.env.prod.example` asks for the same (SEC-07).
pub const MIN_PRODUCTION_UNSUBSCRIBE_SECRET_LEN: usize = 32;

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
    pub smtp_burst: u32,
    pub outbox_retention_days: i64,
    pub email_retention_days: i64,
    pub in_app_retention_days: i64,
    pub in_app_unread_retention_days: i64,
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
            smtp_burst: 1,
            outbox_retention_days: 30,
            email_retention_days: 180,
            in_app_retention_days: 90,
            in_app_unread_retention_days: 180,
            reminder_lead_hours: 24,
            reminder_min_lead_minutes: 60,
        }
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
        if !(1..=100).contains(&self.smtp_burst) {
            return Err("settings.notifications.smtp_burst must be between 1 and 100".to_string());
        }
        positive("outbox_retention_days", self.outbox_retention_days > 0)?;
        positive("email_retention_days", self.email_retention_days > 0)?;
        positive("in_app_retention_days", self.in_app_retention_days > 0)?;
        positive(
            "in_app_unread_retention_days",
            self.in_app_unread_retention_days > 0,
        )?;
        if self.in_app_unread_retention_days < self.in_app_retention_days {
            return Err(
                "settings.notifications.in_app_unread_retention_days must be >= in_app_retention_days"
                    .to_string(),
            );
        }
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

#[cfg(test)]
mod tests {
    use super::*;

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

        for bad_burst in [0, 101] {
            let mut n = NotificationSettings {
                unsubscribe_token_secret: Secret::new("a-test-secret-of-sufficient-length"),
                ..NotificationSettings::default()
            };
            n.smtp_burst = bad_burst;
            assert!(
                n.validate().unwrap_err().contains("smtp_burst"),
                "smtp_burst={bad_burst} must be rejected"
            );
        }
        for ok_burst in [1, 100] {
            let mut n = NotificationSettings {
                unsubscribe_token_secret: Secret::new("a-test-secret-of-sufficient-length"),
                ..NotificationSettings::default()
            };
            n.smtp_burst = ok_burst;
            assert!(
                n.validate().is_ok(),
                "smtp_burst={ok_burst} must be accepted"
            );
        }
    }
}
