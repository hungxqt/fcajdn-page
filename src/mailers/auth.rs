//! Authentication emails (verification, password reset), design 10.4.6 and 10.6.
//!
//! Loco 1.3.1 keeps `mailer::template` crate-private, so the three template files of a mail are
//! rendered here with `tera` directly. Sending always goes through `Mailer::deliver_now`: the
//! job payload must never carry a rendered mail, because the mail contains the raw token.
// The statics hold embedded template directories and follow the starter's naming.
#![allow(non_upper_case_globals)]

use include_dir::{include_dir, Dir};
use loco_rs::mailer::{Email, Mailer};
use tera::{Context, Tera};

use crate::{errors::AppError, settings::AppSettings, workers::auth_email::AuthEmailKind};

static welcome: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/src/mailers/auth/welcome");
static forgot: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/src/mailers/auth/forgot");
static ownership: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/src/mailers/auth/ownership");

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
        raw_token: &str,
    ) -> Result<Email, AppError> {
        let (dir, path, ttl_key, ttl_value) = match kind {
            AuthEmailKind::Verification => (
                &welcome,
                "verify-email",
                "ttl_hours",
                settings.auth.email_verification_ttl_hours,
            ),
            AuthEmailKind::PasswordReset => (
                &forgot,
                "reset-password",
                "ttl_minutes",
                settings.auth.password_reset_ttl_minutes,
            ),
            AuthEmailKind::EmailOwnership => (
                &ownership,
                "me/email-ownership",
                "ttl_hours",
                settings.auth.email_verification_ttl_hours,
            ),
        };
        let link = format!(
            "{}/{path}?token={raw_token}",
            settings.frontend_url.trim_end_matches('/')
        );

        let mut context = Context::new();
        context.insert("name", name);
        context.insert("link", link.as_str());
        context.insert(ttl_key, &ttl_value);

        let tera = load_templates(dir)?;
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

fn load_templates(dir: &Dir<'_>) -> Result<Tera, AppError> {
    let mut tera = Tera::default();
    for file in dir.files() {
        let name = file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AppError::Internal("invalid mail template path".to_string()))?;
        let content = std::str::from_utf8(file.contents())
            .map_err(|e| AppError::Internal(format!("mail template {name} is not UTF-8: {e}")))?;
        tera.add_raw_template(name, content)
            .map_err(|e| AppError::Internal(format!("mail template {name}: {e}")))?;
    }
    Ok(tera)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{
        AppSettings, AuthEmailSettings, AuthSettings, MailSettings, NotificationSettings,
    };

    fn settings() -> AppSettings {
        AppSettings {
            frontend_url: "https://app.example.test/".to_string(),
            mail: MailSettings {
                from: "Event Platform <no-reply@example.test>".to_string(),
                domain: "example.test".to_string(),
            },
            auth: AuthSettings {
                login_max_failed_attempts: 5,
                login_lockout_minutes: 15,
                email_verification_ttl_hours: 24,
                password_reset_ttl_minutes: 30,
                email_resend_cooldown_seconds: 60,
                auth_request_max_age_minutes: 60,
            },
            auth_email: AuthEmailSettings {
                max_retries: 3,
                retry_backoff_seconds: 30,
                priority: 100,
            },
            notifications: NotificationSettings::default(),
            submission_files: Default::default(),
            registration: Default::default(),
            waitlist: Default::default(),
            avatars: Default::default(),
            account_verification: Default::default(),
        }
    }

    #[test]
    fn verification_mail_contains_link_with_token_and_subject() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::Verification,
            "lan@example.test",
            "Lan",
            "tok_123-abc",
        )
        .unwrap();
        let link = "https://app.example.test/verify-email?token=tok_123-abc";
        assert!(email.text.contains(link), "{}", email.text);
        assert!(email.html.contains(link), "{}", email.html);
        assert!(!email.subject.is_empty());
        assert!(!email.subject.contains('\n'));
        assert_eq!(email.to, "lan@example.test");
        assert_eq!(
            email.from.as_deref(),
            Some("Event Platform <no-reply@example.test>")
        );
        assert!(email.text.contains("24 giờ"));
    }

    #[test]
    fn reset_mail_uses_reset_path_and_minutes() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::PasswordReset,
            "lan@example.test",
            "Lan",
            "tok_456",
        )
        .unwrap();
        assert!(email
            .text
            .contains("https://app.example.test/reset-password?token=tok_456"));
        assert!(email.text.contains("30 phút"));
        assert!(email.html.contains("30 phút"));
    }

    #[test]
    fn ownership_mail_uses_ownership_path_and_hours() {
        let email = AuthMailer::build_email(
            &settings(),
            AuthEmailKind::EmailOwnership,
            "lan@example.test",
            "Lan",
            "tok_789",
        )
        .unwrap();
        let link = "https://app.example.test/me/email-ownership?token=tok_789";
        assert!(email.text.contains(link), "{}", email.text);
        assert!(email.html.contains(link), "{}", email.html);
        assert!(email.text.contains("24 giờ"));
        assert!(email.html.contains("24 giờ"));
        assert!(!email.subject.is_empty());
        assert!(!email.subject.contains('\n'));
    }

    #[test]
    fn user_supplied_name_is_never_echoed_in_auth_mails() {
        // SEC-03: the address may not belong to the person who typed the name.
        for kind in [
            AuthEmailKind::Verification,
            AuthEmailKind::PasswordReset,
            AuthEmailKind::EmailOwnership,
        ] {
            let email = AuthMailer::build_email(
                &settings(),
                kind,
                "x@example.test",
                "Lan

SECURITY ALERT <script>alert(1)</script>",
                "tok",
            )
            .unwrap();
            for body in [&email.text, &email.html] {
                assert!(!body.contains("SECURITY ALERT"), "{body}");
                assert!(!body.contains("<script>"), "{body}");
            }
        }
    }
}
