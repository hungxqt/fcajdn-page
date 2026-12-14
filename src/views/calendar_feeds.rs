//! Views for personal calendar subscription feeds (`P4-F07`).

use serde::Serialize;
use ts_rs::TS;

use crate::{models::user_calendar_feeds, views::common::rfc3339};

/// Authenticated user's personal calendar subscription metadata and preferences (`P4-F07`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct MyCalendarFeedView {
    pub has_token: bool,
    pub public_feed_url: String,
    pub feed_url: Option<String>,
    pub rotated_at: Option<String>,
    pub last_fetched_at: Option<String>,
    pub revoked_at: Option<String>,
    pub include_volunteer_shifts: bool,
    pub reminder_minutes: Option<i16>,
}

impl MyCalendarFeedView {
    /// Construct view from an optional `user_calendar_feeds` row.
    /// Secret raw `feed_url` is returned ONLY on immediate mint/rotation responses.
    #[must_use]
    pub fn from_row(
        frontend_url: &str,
        row: Option<&user_calendar_feeds::Model>,
        raw_feed_url: Option<String>,
    ) -> Self {
        let frontend = frontend_url.trim_end_matches('/');
        let public_feed_url = format!("{frontend}/api/v1/events/feed.ics");
        match row {
            Some(r) => {
                let active = r.has_active_token();
                Self {
                    has_token: active,
                    public_feed_url,
                    feed_url: if active { raw_feed_url } else { None },
                    rotated_at: active.then(|| rfc3339(r.rotated_at)),
                    last_fetched_at: r.last_fetched_at.map(rfc3339),
                    revoked_at: r.revoked_at.map(rfc3339),
                    include_volunteer_shifts: r.include_volunteer_shifts,
                    reminder_minutes: r.reminder_minutes,
                }
            }
            None => Self {
                has_token: false,
                public_feed_url,
                feed_url: None,
                rotated_at: None,
                last_fetched_at: None,
                revoked_at: None,
                include_volunteer_shifts: true,
                reminder_minutes: None,
            },
        }
    }
}
