//! Notification views (design 8.4, 8.8). Never carry numeric ids (other than the two fan-out
//! positions of #43, which the design lists), unmasked recipient addresses, `message_id`,
//! lease fields or tokens.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::{email_notifications::Model as Email, notification_preferences::NotificationType},
    services::{
        admin_notifications::EventSummary, email_notifications::mask_email,
        notification_preferences::PreferenceState,
    },
    views::common::rfc3339,
};

/// One entry of #11 / #12.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PreferenceView {
    #[serde(rename = "type")]
    pub notification_type: String,
    pub email_enabled: bool,
    pub consented_at: Option<String>,
}

impl PreferenceView {
    #[must_use]
    pub fn new(state: &PreferenceState) -> Self {
        Self {
            notification_type: state.notification_type.as_str().to_string(),
            email_enabled: state.email_enabled,
            consented_at: state.consented_at.map(rfc3339),
        }
    }
}

/// `{"data": [...]}` of #11 and #12.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PreferencesResponse {
    pub data: Vec<PreferenceView>,
}

impl PreferencesResponse {
    #[must_use]
    pub fn new(states: &[PreferenceState]) -> Self {
        Self {
            data: states.iter().map(PreferenceView::new).collect(),
        }
    }
}

/// Response of #13.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UnsubscribeView {
    #[serde(rename = "type")]
    pub notification_type: String,
    pub email_enabled: bool,
}

impl UnsubscribeView {
    #[must_use]
    pub fn new(kind: NotificationType) -> Self {
        Self {
            notification_type: kind.as_str().to_string(),
            email_enabled: false,
        }
    }
}

/// Response of #43: exactly the keys of design 8.8. The outbox fields are `null` for an event
/// without an outbox row. `fanout_cursor` and `fanout_upper_bound` are internal user-id positions
/// of the fan-out (the design lists them for the admin view), not references to users.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct NotificationSummaryView {
    pub event_id: Uuid,
    pub outbox_status: Option<String>,
    pub outbox_attempts: Option<i32>,
    #[ts(type = "number | null")]
    pub fanout_cursor: Option<i64>,
    #[ts(type = "number | null")]
    pub fanout_upper_bound: Option<i64>,
    pub recipients_created: Option<i32>,
    #[ts(type = "number")]
    pub total: i64,
    #[ts(type = "number")]
    pub pending: i64,
    #[ts(type = "number")]
    pub sending: i64,
    #[ts(type = "number")]
    pub sent: i64,
    #[ts(type = "number")]
    pub failed: i64,
    #[ts(type = "number")]
    pub skipped: i64,
}

impl NotificationSummaryView {
    #[must_use]
    pub fn new(summary: &EventSummary) -> Self {
        let outbox = summary.outbox.as_ref();
        let c = &summary.counts;
        Self {
            event_id: summary.event_pid,
            outbox_status: outbox.map(|o| o.status.clone()),
            outbox_attempts: outbox.map(|o| o.attempts),
            fanout_cursor: outbox.map(|o| o.fanout_cursor),
            fanout_upper_bound: outbox.and_then(|o| o.fanout_upper_bound),
            recipients_created: outbox.map(|o| o.recipients_created),
            total: c.total,
            pending: c.pending,
            sending: c.sending,
            sent: c.sent,
            failed: c.failed,
            skipped: c.skipped,
        }
    }
}

/// `event {id, title}` of an email row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EmailEventView {
    pub id: Uuid,
    pub title: String,
}

/// One row of #44 and the body of #45.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEmailView {
    pub id: Uuid,
    #[ts(
        type = "'event_published' | 'attendee_application_received' | 'attendee_application_reviewed' | 'attendee_registration_revoked' | 'speaker_submission_received' | 'speaker_submission_reviewed' | 'speaker_submission_revoked' | 'speaker_submission_revision_requested' | 'event_cancelled' | 'event_schedule_changed' | 'event_reminder_24h' | 'event_announcement' | 'admin_finalize_reminder' | 'co_speaker_invited' | 'post_event_followup' | 'volunteer_application_received' | 'volunteer_assignment_reviewed' | 'volunteer_assignment_completed' | 'volunteer_reminder'"
    )]
    pub notification_type: String,
    pub status: String,
    /// Masked with `mask_email` (`l***@example.com`).
    pub recipient_email: String,
    pub attempts: i32,
    pub last_error_code: Option<String>,
    pub last_error: Option<String>,
    pub event: Option<EmailEventView>,
    pub created_at: String,
    pub sent_at: Option<String>,
    pub failed_at: Option<String>,
    pub skipped_reason: Option<String>,
}

impl AdminEmailView {
    #[must_use]
    pub fn new(email: &Email, event: Option<(Uuid, String)>) -> Self {
        Self {
            id: email.pid,
            notification_type: email.notification_type.clone(),
            status: email.status.clone(),
            recipient_email: mask_email(&email.recipient_email),
            attempts: email.attempts,
            last_error_code: email.last_error_code.clone(),
            last_error: email.last_error.clone(),
            event: event.map(|(id, title)| EmailEventView { id, title }),
            created_at: rfc3339(email.created_at),
            sent_at: email.sent_at.map(rfc3339),
            failed_at: email.failed_at.map(rfc3339),
            skipped_reason: email.skipped_reason.clone(),
        }
    }
}

/// Scoped series or topic-tag notification subscription preference (`Finding 34`).
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
pub struct SubscriptionPreferenceView {
    pub id: String,
    pub kind: String,
    pub series_id: Option<uuid::Uuid>,
    pub series_slug: Option<String>,
    pub series_title: Option<String>,
    pub topic_tag: Option<String>,
    pub email_enabled: bool,
    pub consented_at: Option<String>,
}

impl From<crate::models::notification_preferences::ScopedSubscriptionRow>
    for SubscriptionPreferenceView
{
    fn from(row: crate::models::notification_preferences::ScopedSubscriptionRow) -> Self {
        let (id, kind) = if let Some(series_id) = row.series_pid {
            (format!("series:{series_id}"), "series".to_string())
        } else {
            let tag = row.topic_tag.clone().unwrap_or_default();
            (format!("tag:{tag}"), "topic_tag".to_string())
        };
        Self {
            id,
            kind,
            series_id: row.series_pid,
            series_slug: row.series_slug,
            series_title: row.series_title,
            topic_tag: row.topic_tag,
            email_enabled: row.email_enabled,
            consented_at: row.consented_at.map(crate::views::common::rfc3339),
        }
    }
}

/// Collection of scoped series/topic-tag notification subscriptions (`Finding 34`).
#[derive(Debug, serde::Serialize, ts_rs::TS)]
pub struct SubscriptionsResponse {
    pub data: Vec<SubscriptionPreferenceView>,
}

impl SubscriptionsResponse {
    #[must_use]
    pub fn new(rows: &[crate::models::notification_preferences::ScopedSubscriptionRow]) -> Self {
        Self {
            data: rows
                .iter()
                .cloned()
                .map(SubscriptionPreferenceView::from)
                .collect(),
        }
    }
}
