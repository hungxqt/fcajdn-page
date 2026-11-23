use std::time::Duration;

use loco_rs::app::AppContext;

use crate::{
    mailers::event_notifications::{EventNotificationMailer, OutboundEmail},
    settings::NotificationSettings,
    workers::auth_email::{classify_send_with_diagnostic, SendOutcome},
};

/// What SMTP said, classified per design 10.8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendResult {
    /// SMTP 250.
    Sent,
    /// Worth retrying. `outcome_unknown`: the provider may have accepted the message (timeout).
    Transient {
        code: &'static str,
        outcome_unknown: bool,
    },
    /// Retrying cannot help (SMTP 5xx, bad address, message build error, no mailer).
    Permanent(&'static str),
}

pub async fn send_with_diagnostic(
    ctx: &AppContext,
    s: &NotificationSettings,
    email_notification_id: i64,
    outbound: &OutboundEmail,
) -> (SendResult, Option<String>) {
    let timeout = Duration::from_secs(s.send_timeout_seconds);
    let result = tokio::time::timeout(
        timeout,
        EventNotificationMailer::deliver_outbound(ctx, outbound),
    )
    .await;
    let (outcome, diag) = classify_send_with_diagnostic(result);
    (to_send_result(email_notification_id, outcome), diag)
}

/// Send the mail through `EventNotificationMailer::deliver_outbound`, bounded by `send_timeout`.
/// Starts SMTP: call it only after `revalidate` returned `true`. `email_notification_id` is for
/// logs only. There is no way to cancel once `DATA` went out.
pub async fn send(
    ctx: &AppContext,
    s: &NotificationSettings,
    email_notification_id: i64,
    outbound: &OutboundEmail,
) -> SendResult {
    send_with_diagnostic(ctx, s, email_notification_id, outbound)
        .await
        .0
}

/// Map the shared classification onto the notification vocabulary (6.10 / 10.8).
fn to_send_result(email_notification_id: i64, outcome: SendOutcome) -> SendResult {
    match outcome {
        SendOutcome::Sent => SendResult::Sent,
        SendOutcome::Transient(code) => {
            let code = notification_error_code(code);
            SendResult::Transient {
                code,
                outcome_unknown: code == "timeout",
            }
        }
        SendOutcome::Permanent("message_build_error" | "mailer_not_configured") => {
            tracing::error!(
                email_notification_id,
                error_code = "render_error",
                "notification mail could not be built or sent by the mailer"
            );
            SendResult::Permanent("render_error")
        }
        SendOutcome::Permanent(code) => SendResult::Permanent(code),
    }
}

/// Map the shared SMTP classification (auth emails keep the finer codes) onto the vocabulary of
/// 6.10 / 10.8: a lettre `smtp_timeout` is a `timeout` (outcome unknown); connection, TLS and
/// other mailer errors are `smtp_transient`.
fn notification_error_code(code: &'static str) -> &'static str {
    match code {
        "timeout" | "smtp_timeout" => "timeout",
        _ => "smtp_transient",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_outcomes_use_the_design_vocabulary() {
        let t = |c| to_send_result(1, SendOutcome::Transient(c));
        let timeout = SendResult::Transient {
            code: "timeout",
            outcome_unknown: true,
        };
        assert_eq!(t("timeout"), timeout);
        assert_eq!(t("smtp_timeout"), timeout);
        for code in [
            "smtp_transient",
            "smtp_connection",
            "smtp_tls",
            "mailer_error",
        ] {
            assert_eq!(
                t(code),
                SendResult::Transient {
                    code: "smtp_transient",
                    outcome_unknown: false
                },
                "{code}"
            );
        }
        let p = |c| to_send_result(1, SendOutcome::Permanent(c));
        assert_eq!(
            p("message_build_error"),
            SendResult::Permanent("render_error")
        );
        assert_eq!(
            p("mailer_not_configured"),
            SendResult::Permanent("render_error")
        );
        assert_eq!(p("smtp_permanent"), SendResult::Permanent("smtp_permanent"));
        assert_eq!(
            p("invalid_address"),
            SendResult::Permanent("invalid_address")
        );
        assert_eq!(to_send_result(1, SendOutcome::Sent), SendResult::Sent);
    }
}
