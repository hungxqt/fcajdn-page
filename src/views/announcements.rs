//! JSON view types for organizer event announcements (`API-107..109`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::event_announcements::{AnnouncementAudience, AnnouncementWithAuthor},
    services::admin_notifications::StatusCounts,
    views::{common::rfc3339, speaker_submissions::ReviewerView},
};

/// Per-announcement email delivery breakdown (`API-107` / `API-108`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, TS)]
pub struct AnnouncementDeliveryView {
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

impl From<StatusCounts> for AnnouncementDeliveryView {
    fn from(counts: StatusCounts) -> Self {
        Self {
            total: counts.total,
            pending: counts.pending,
            sending: counts.sending,
            sent: counts.sent,
            failed: counts.failed,
            skipped: counts.skipped,
        }
    }
}

/// Admin announcement item (`API-107`, `API-108`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminAnnouncementView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub audience: AnnouncementAudience,
    pub subject: String,
    pub body_markdown: String,
    pub email_dispatched: bool,
    pub author: ReviewerView,
    pub delivery: Option<AnnouncementDeliveryView>,
    pub created_at: String,
}

impl AdminAnnouncementView {
    #[must_use]
    pub fn from_row(
        event_pid: Uuid,
        row: AnnouncementWithAuthor,
        counts: Option<StatusCounts>,
    ) -> Self {
        let audience = row.announcement.audience_enum();
        let email_dispatched = row.announcement.email_dispatched;
        Self {
            id: row.announcement.pid,
            event_id: event_pid,
            audience,
            subject: row.announcement.subject,
            body_markdown: row.announcement.body_markdown,
            email_dispatched,
            author: ReviewerView {
                id: row.author_pid,
                name: row.author_name,
            },
            delivery: if email_dispatched {
                Some(counts.unwrap_or_default().into())
            } else {
                None
            },
            created_at: rfc3339(row.announcement.created_at),
        }
    }
}

/// Participant-visible announcement item (`API-109`).
/// Omits admin-only delivery metrics and author user ID/email.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ParticipantAnnouncementView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub audience: AnnouncementAudience,
    pub subject: String,
    pub body_markdown: String,
    pub author_name: String,
    pub created_at: String,
}

impl ParticipantAnnouncementView {
    #[must_use]
    pub fn from_row(event_pid: Uuid, row: AnnouncementWithAuthor) -> Self {
        let audience = row.announcement.audience_enum();
        Self {
            id: row.announcement.pid,
            event_id: event_pid,
            audience,
            subject: row.announcement.subject,
            body_markdown: row.announcement.body_markdown,
            author_name: row.author_name,
            created_at: rfc3339(row.announcement.created_at),
        }
    }
}
