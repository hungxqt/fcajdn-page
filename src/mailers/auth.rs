//! Authentication emails (verification, password reset), design 10.4.6 and 10.6.
//!
//! Loco 1.3.1 keeps `mailer::template` crate-private, so the three template files of a mail are
//! rendered here with `tera` directly. Sending always goes through `Mailer::deliver_now`: the
//! job payload must never carry a rendered mail, because the mail contains the raw token.
// The statics hold embedded template directories and follow the starter's naming.
#![allow(non_upper_case_globals)]

use include_dir::include_dir;
use loco_rs::mailer::{Email, Mailer};
use tera::Context;

use super::EmbeddedTemplates;

use crate::{errors::AppError, settings::AppSettings, workers::auth_email::AuthEmailKind};

static welcome: EmbeddedTemplates =
    EmbeddedTemplates::new(include_dir!("$CARGO_MANIFEST_DIR/src/mailers/auth/welcome"));
static forgot: EmbeddedTemplates =
    EmbeddedTemplates::new(include_dir!("$CARGO_MANIFEST_DIR/src/mailers/auth/forgot"));
static ownership: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/ownership"
));
static email_change_confirm: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/email_change_confirm"
));
static email_change_notice: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/email_change_notice"
));
static security_google_linked: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/security_google_linked"
));
static security_google_unlinked: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/security_google_unlinked"
));
static security_password_set: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/security_password_set"
));
static security_password_removed: EmbeddedTemplates = EmbeddedTemplates::new(include_dir!(
    "$CARGO_MANIFEST_DIR/src/mailers/auth/security_password_removed"
));

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityAlertKind {
    GoogleLinked,
    GoogleUnlinked,
    PasswordSet,
    PasswordRemoved,
}

impl SecurityAlertKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoogleLinked => "google_linked",
            Self::GoogleUnlinked => "google_unlinked",
            Self::PasswordSet => "password_set",
            Self::PasswordRemoved => "password_removed",
        }
    }
}

#[allow(clippy::module_name_repetitions)]
pub struct AuthMailer {}

impl Mailer for AuthMailer {}

impl AuthMailer {
    /// Render the mail for `kind`. `raw_token` ends up only in the link inside the returned
    /// `Email`; the caller must not log or store the result.
    ///
    /// # Errors
    /// `AppError::Internal` when a template is missing or fails to render.
    pub fn build_email(
        settings: &AppSettings,
        kind: AuthEmailKind,
        to: &str,
        name: &str,
        raw_token: Option<&str>,
    ) -> Result<Email, AppError> {
        let base_url = settings.frontend_url.trim_end_matches('/');
        let (dir, link, ttl_key, ttl_value) = match kind {
            AuthEmailKind::Verification => {
                let tok = raw_token.ok_or_else(|| {
                    AppError::Internal("verification email requires raw_token".to_string())
                })?;
                (
                    &welcome,
                    format!("{base_url}/verify-email?token={tok}"),
                    "ttl_hours",
                    settings.auth.email_verification_ttl_hours,
                )
            }
            AuthEmailKind::PasswordReset => {
                let tok = raw_token.ok_or_else(|| {
                    AppError::Internal("password reset email requires raw_token".to_string())
                })?;
                (
                    &forgot,
                    format!("{base_url}/reset-password?token={tok}"),
                    "ttl_minutes",
                    settings.auth.password_reset_ttl_minutes,
                )
            }
            AuthEmailKind::EmailOwnership => {
                let tok = raw_token.ok_or_else(|| {
                    AppError::Internal("email ownership email requires raw_token".to_string())
                })?;
                (
                    &ownership,
                    format!("{base_url}/me/email-ownership?token={tok}"),
                    "ttl_hours",
                    settings.auth.email_verification_ttl_hours,
                )
            }
            AuthEmailKind::EmailChangeConfirm => {
                let tok = raw_token.ok_or_else(|| {
                    AppError::Internal("email change confirm email requires raw_token".to_string())
                })?;
                (
                    &email_change_confirm,
                    format!("{base_url}/me/email-change?token={tok}"),
                    "ttl_hours",
                    settings.auth.email_verification_ttl_hours,
                )
            }
            // The account page (cancel the request, change the password, sign out everywhere) lives at
            // `/settings/notifications`; `/me` is the My events list.
            AuthEmailKind::EmailChangeNotice => (
                &email_change_notice,
                format!("{base_url}/settings/notifications#email-change"),
                "ttl_hours",
                settings.auth.email_verification_ttl_hours,
            ),
        };

        let mut context = Context::new();
        context.insert("name", name);
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("link", link.as_str());
        context.insert(ttl_key, &ttl_value);

        let tera = dir.get()?;
        let render = |file: &str| -> Result<String, AppError> {
            tera.render(file, &context)
                .map_err(|e| AppError::Internal(format!("render {file}: {e}")))
        };

        Ok(Email {
            from: Some(settings.mail.from.clone()),
            to: to.to_string(),
            subject: render("subject.t")?.trim().to_string(),
            text: render("text.t")?,
            html: render("html.t")?,
            ..Default::default()
        })
    }

    /// Render an out-of-band credential/identity security alert email (no secrets or links with tokens).
    ///
    /// # Errors
    /// `AppError::Internal` when template rendering fails.
    pub fn build_security_alert(
        settings: &AppSettings,
        kind: SecurityAlertKind,
        to: &str,
        name: &str,
    ) -> Result<Email, AppError> {
        let dir = match kind {
            SecurityAlertKind::GoogleLinked => &security_google_linked,
            SecurityAlertKind::GoogleUnlinked => &security_google_unlinked,
            SecurityAlertKind::PasswordSet => &security_password_set,
            SecurityAlertKind::PasswordRemoved => &security_password_removed,
        };
        let base_url = settings.frontend_url.trim_end_matches('/');
        let security_url = format!("{base_url}/me/profile/security#security-methods");
        let mut context = Context::new();
        context.insert("name", name);
        context.insert("contact_url", settings.mail.contact_url.as_str());
        context.insert("link", security_url.as_str());

        let tera = dir.get()?;
        let render = |file: &str| -> Result<String, AppError> {
            tera.render(file, &context)
                .map_err(|e| AppError::Internal(format!("render {file}: {e}")))
        };

        Ok(Email {
            from: Some(settings.mail.from.clone()),
            to: to.to_string(),
            subject: render("subject.t")?.trim().to_string(),
            text: render("text.t")?,
            html: render("html.t")?,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{
        AppSettings, AuthEmailSettings, AuthSettings, MailSettings, NotificationSettings,
    };

    const CONTACT: &str = "https://contact.example.test/group";

    fn settings() -> AppSettings {
        AppSettings {
            frontend_url: "https://app.example.test/".to_string(),
            mail: MailSettings {
                from: "Event Platform <no-reply@example.test>".to_string(),
                domain: "example.test".to_string(),
                webhook_enabled: false,
                webhook_secret: crate::settings::Secret::default(),
                webhook_replay_window_seconds: 300,
                contact_url: CONTACT.to_string(),
            },
            auth: AuthSettings {
                login_max_failed_attempts: 5,
                login_lockout_minutes: 15,
                email_verification_ttl_hours: 24,
                password_reset_ttl_minutes: 30,
                email_resend_cooldown_seconds: 60,
                auth_request_max_age_minutes: 60,
                mfa_encryption_key: crate::settings::Secret::new(
                    crate::settings::TEST_MFA_ENCRYPTION_KEY_PLACEHOLDER,
                ),
                mfa_issuer: "EventHub".to_string(),
                mfa_challenge_ttl_seconds: 300,
                mfa_setup_ttl_minutes: 30,
                unverified_reclaim_after_minutes: 1440,
            },
            auth_email: AuthEmailSettings {
                max_retries: 3,
                retry_backoff_seconds: 30,
                priority: 100,
            },
            notifications: NotificationSettings::default(),
            submission_files: Default::default(),
            registration: Default::default(),
            participation: Default::default(),
            avatars: Default::default(),
            event_banners: Default::default(),
            event_photos: Default::default(),
            sponsor_logos: Default::default(),
            account_verification: Default::default(),
            feedback: Default::default(),
            admin_manual_email: Default::default(),
            auth_session: Default::default(),
            seo: Default::default(),
            announcements: Default::default(),
            metrics: Default::default(),
            event_staff: Default::default(),
            http_rate_limit: Default::default(),
            calendar_feeds: Default::default(),
            live_interaction: Default::default(),
            google_oauth: Default::default(),
            step_up: Default::default(),
            chatops: Default::default(),
            community_impact: Default::default(),
            realtime: Default::default(),
            theme: Default::default(),
            contributions: Default::default(),
        }
    }

    #[test]
    fn verification_mail_contains_link_with_token_and_subject() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::Verification,
            "lan@example.test",
            "Lan",
            Some("tok_123-abc"),
        )
        .unwrap();
        let link = "https://app.example.test/verify-email?token=tok_123-abc";
        assert!(email.text.contains(link), "{}", email.text);
        assert!(email.html.contains(link), "{}", email.html);
        assert_eq!(
            email.subject,
            "[FCAJ] Verify your email address for FCAJ Da Nang"
        );
        assert_eq!(email.to, "lan@example.test");
        assert_eq!(
            email.from.as_deref(),
            Some("Event Platform <no-reply@example.test>")
        );
        assert!(email.text.contains("24 hours"), "{}", email.text);
        assert!(email.html.contains("24 hours"), "{}", email.html);
    }

    #[test]
    fn reset_mail_uses_reset_path_and_minutes() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::PasswordReset,
            "lan@example.test",
            "Lan",
            Some("tok_456"),
        )
        .unwrap();
        assert!(email
            .text
            .contains("https://app.example.test/reset-password?token=tok_456"));
        assert_eq!(email.subject, "[FCAJ] Reset your FCAJ Da Nang password");
        assert!(email.text.contains("30 minutes"), "{}", email.text);
        assert!(email.html.contains("30 minutes"), "{}", email.html);
    }

    #[test]
    fn ownership_mail_uses_ownership_path_and_hours() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::EmailOwnership,
            "lan@example.test",
            "Lan",
            Some("tok_789"),
        )
        .unwrap();
        let link = "https://app.example.test/me/email-ownership?token=tok_789";
        assert!(email.text.contains(link), "{}", email.text);
        assert!(email.html.contains(link), "{}", email.html);
        assert!(email.text.contains("24 hours"));
        assert!(email.html.contains("24 hours"));
        assert_eq!(email.subject, "[FCAJ] Confirm you own this email address");
    }

    #[test]
    fn email_change_confirm_and_notice_mails_follow_sec03_and_link_contracts() {
        let confirm = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::EmailChangeConfirm,
            "new@example.test",
            "Lan",
            Some("tok_chg"),
        )
        .unwrap();
        let confirm_link = "https://app.example.test/me/email-change?token=tok_chg";
        assert!(confirm.text.contains(confirm_link), "{}", confirm.text);
        assert!(confirm.html.contains(confirm_link), "{}", confirm.html);
        assert!(confirm.text.contains("24 hours"));
        assert!(confirm.html.contains("24 hours"));
        assert_eq!(confirm.subject, "[FCAJ] Confirm your new email address");

        let notice = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::EmailChangeNotice,
            "old@example.test",
            "Lan",
            None,
        )
        .unwrap();
        let account_link = "https://app.example.test/settings/notifications#email-change";
        assert!(notice.text.contains(account_link), "{}", notice.text);
        assert!(notice.html.contains(account_link), "{}", notice.html);
        assert!(!notice.text.contains("https://app.example.test/me\n"));
        assert!(!notice.html.contains("href=\"https://app.example.test/me\""));
        assert!(!notice.text.contains("?token="));
        assert!(!notice.html.contains("?token="));
        assert_eq!(
            notice.subject,
            "[FCAJ] Email change requested for your FCAJ Da Nang account"
        );
    }

    #[test]
    fn security_alerts_render_all_four_kinds_with_account_return_link() {
        let settings = settings();
        let security_url = "https://app.example.test/me/profile/security#security-methods";
        for (kind, subject) in [
            (
                SecurityAlertKind::GoogleLinked,
                "[FCAJ] Google Sign-In linked to your FCAJ Da Nang account",
            ),
            (
                SecurityAlertKind::GoogleUnlinked,
                "[FCAJ] Google Sign-In unlinked from your FCAJ Da Nang account",
            ),
            (
                SecurityAlertKind::PasswordSet,
                "[FCAJ] Local password added to your FCAJ Da Nang account",
            ),
            (
                SecurityAlertKind::PasswordRemoved,
                "[FCAJ] Local password removed from your FCAJ Da Nang account",
            ),
        ] {
            let email =
                AuthMailer::build_security_alert(&settings, kind, "lan@example.test", "Lan")
                    .unwrap();
            assert_eq!(email.subject, subject);
            assert!(email.text.contains(security_url), "{kind:?}");
            assert!(
                email.html.contains(&format!("href=\"{security_url}\"")),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn contact_url_defaults_to_the_facebook_group() {
        let mail: MailSettings =
            serde_json::from_value(serde_json::json!({"from": "a", "domain": "b"})).unwrap();
        assert_eq!(
            mail.contact_url,
            "https://www.facebook.com/groups/1829595901579920"
        );
    }

    #[test]
    fn every_auth_mail_is_clean_english_with_hyperlinked_phrases_only() {
        for kind in [
            AuthEmailKind::Verification,
            AuthEmailKind::PasswordReset,
            AuthEmailKind::EmailOwnership,
            AuthEmailKind::EmailChangeConfirm,
            AuthEmailKind::EmailChangeNotice,
        ] {
            let tok = if kind == AuthEmailKind::EmailChangeNotice {
                None
            } else {
                Some("tok_1")
            };
            let email =
                AuthMailer::build_email(&settings(), kind, "x@example.test", "Lan", tok).unwrap();
            assert!(email.subject.starts_with("[FCAJ] "), "{kind:?}");
            assert!(email.html.contains("<html lang=\"en\">"), "{kind:?}");
            for (part, content) in [
                ("subject", &email.subject),
                ("text", &email.text),
                ("html", &email.html),
            ] {
                assert!(content.is_ascii(), "{kind:?} {part}: {content}");
                assert!(
                    !content.contains("{{") && !content.contains("{%"),
                    "{kind:?} {part}"
                );
            }
            // The primary link is the same in both versions; the contact line is a link too.
            let link = email
                .text
                .split_whitespace()
                .find(|w| w.starts_with("https://app.example.test"))
                .unwrap_or_else(|| panic!("{kind:?}: no link in text"));
            assert!(email.html.contains(link), "{kind:?}");
            assert!(email.text.contains(CONTACT), "{kind:?}");
            assert!(email.html.contains(CONTACT), "{kind:?}");
            // No raw URL as visible text in HTML: hrefs only.
            let mut visible = String::new();
            let mut rest = email.html.as_str();
            while let Some(at) = rest.find("href=\"") {
                visible.push_str(&rest[..at]);
                let value = &rest[at + 6..];
                rest = &value[value.find('"').map_or(value.len(), |end| end + 1)..];
            }
            visible.push_str(rest);
            assert!(!visible.contains("http"), "{kind:?}: {visible}");
        }
    }

    #[test]
    fn user_supplied_name_is_never_echoed_in_auth_mails() {
        // SEC-03: the address may not belong to the person who typed the name.
        for kind in [
            AuthEmailKind::Verification,
            AuthEmailKind::PasswordReset,
            AuthEmailKind::EmailOwnership,
            AuthEmailKind::EmailChangeConfirm,
            AuthEmailKind::EmailChangeNotice,
        ] {
            let tok = if kind == AuthEmailKind::EmailChangeNotice {
                None
            } else {
                Some("tok")
            };
            let email = AuthMailer::build_email(
                &settings(),
                kind,
                "x@example.test",
                "Lan

SECURITY ALERT <script>alert(1)</script>",
                tok,
            )
            .unwrap();
            for body in [&email.text, &email.html] {
                assert!(!body.contains("SECURITY ALERT"), "{body}");
                assert!(!body.contains("<script>"), "{body}");
            }
        }
    }
}
