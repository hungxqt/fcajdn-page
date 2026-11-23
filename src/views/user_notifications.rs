//! Persistent in-app notification views (`API-125..127`, Wave 4 Finding 25).
//! Strictly excludes numeric DB IDs, PII emails, tokens, and online meeting URLs.

use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::user_notifications::UserNotificationRow,
    views::common::{rfc3339, PageMeta},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct UserNotificationView {
    pub id: Uuid,
    pub notification_type: String,
    pub title: String,
    pub body: String,
    pub target_path: String,
    pub event_id: Option<Uuid>,
    pub read: bool,
    pub read_at: Option<String>,
    pub created_at: String,
}

impl UserNotificationView {
    #[must_use]
    pub fn from_row(row: UserNotificationRow) -> Self {
        let n = row.notification;
        Self {
            id: n.pid,
            notification_type: n.notification_type,
            title: n.title,
            body: n.body,
            target_path: n.target_path,
            event_id: row.event_pid,
            read: n.read_at.is_some(),
            read_at: n.read_at.map(rfc3339),
            created_at: rfc3339(n.created_at),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct UserNotificationListResponse {
    pub data: Vec<UserNotificationView>,
    #[ts(as = "PageMeta")]
    pub meta: PagerMeta,
    #[ts(type = "number")]
    pub unread_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MarkNotificationReadResponse {
    pub notification: UserNotificationView,
    #[ts(type = "number")]
    pub unread_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct MarkAllNotificationsReadResponse {
    #[ts(type = "number")]
    pub updated_count: u64,
    #[ts(type = "number")]
    pub unread_count: i64,
}
