//! Persistent organizer event announcements and audience delivery tracking (Wave 3 Finding 15).

use std::{collections::HashMap, fmt, str::FromStr};

use chrono::Utc;
use sea_orm::{
    prelude::*, ConnectionTrait, DatabaseBackend, DatabaseTransaction, DbErr, Statement,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::outbox_events::{
        event_announcement_dedupe_key, AGGREGATE_EVENT_ANNOUNCEMENT, EVENT_ANNOUNCEMENT,
    },
    services::admin_notifications::StatusCounts,
    settings::AnnouncementSettings,
};

pub use super::_entities::event_announcements::{ActiveModel, Column, Entity, Model};

#[async_trait::async_trait]
impl sea_orm::ActiveModelBehavior for ActiveModel {}

pub const SUBJECT_MIN_LEN: usize = 3;
pub const SUBJECT_MAX_LEN: usize = 160;
pub const BODY_MIN_LEN: usize = 10;
pub const BODY_MAX_LEN: usize = 10_000;

/// Target audience segment for an organizer announcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementAudience {
    AllConfirmed,
    ConfirmedAttendees,
    ApprovedSpeakers,
}

impl AnnouncementAudience {
    pub const ALL: [Self; 3] = [
        Self::AllConfirmed,
        Self::ConfirmedAttendees,
        Self::ApprovedSpeakers,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AllConfirmed => "all_confirmed",
            Self::ConfirmedAttendees => "confirmed_attendees",
            Self::ApprovedSpeakers => "approved_speakers",
        }
    }

    /// Human-readable Vietnamese audience description used in emails.
    #[must_use]
    pub const fn label_vi(self) -> &'static str {
        match self {
            Self::AllConfirmed => "Tất cả người tham dự đã xác nhận & diễn giả đã duyệt",
            Self::ConfirmedAttendees => "Người tham dự đã xác nhận",
            Self::ApprovedSpeakers => "Diễn giả đã duyệt",
        }
    }
}

impl fmt::Display for AnnouncementAudience {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AnnouncementAudience {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "all_confirmed" => Ok(Self::AllConfirmed),
            "confirmed_attendees" => Ok(Self::ConfirmedAttendees),
            "approved_speakers" => Ok(Self::ApprovedSpeakers),
            _ => Err(()),
        }
    }
}

/// Result of checking per-event announcement rate limits inside the event lock transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateLimitCheck {
    Allowed,
    CooldownExceeded { retry_after_seconds: u64 },
    WindowCapExceeded { retry_after_seconds: u64 },
}

/// Announcement row paired with author metadata (`API-103` / `API-104`).
#[derive(Debug, Clone)]
pub struct AnnouncementWithAuthor {
    pub announcement: Model,
    pub author_pid: Uuid,
    pub author_name: String,
}

/// Paginated query result for admin and participant announcement lists.
#[derive(Debug, Clone)]
pub struct AnnouncementPage {
    pub items: Vec<AnnouncementWithAuthor>,
    pub total_items: u64,
    pub page: u64,
    pub page_size: u64,
}

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

impl Model {
    #[must_use]
    pub fn audience_enum(&self) -> AnnouncementAudience {
        self.audience
            .parse()
            .expect("DB check ck_event_announcements_audience guarantees valid audience")
    }

    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Option<Self>, DbErr> {
        Entity::find().filter(Column::Pid.eq(pid)).one(db).await
    }

    /// Enforce per-event rolling 24h cap and minimum cooldown under `events FOR UPDATE`.
    pub async fn check_rate_limit_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        settings: &AnnouncementSettings,
    ) -> Result<RateLimitCheck, DbErr> {
        let row = tx
            .query_one_raw(stmt(
                r"SELECT
    count(*) FILTER (WHERE created_at >= now() - interval '24 hours')::bigint AS count_24h,
    COALESCE(
        CEIL(EXTRACT(EPOCH FROM (
            max(created_at) + make_interval(secs => $2::double precision) - now()
        )))::bigint,
        0
    ) AS cooldown_remaining_secs,
    COALESCE(
        CEIL(EXTRACT(EPOCH FROM (
            (min(created_at) FILTER (WHERE created_at >= now() - interval '24 hours') + interval '24 hours') - now()
        )))::bigint,
        0
    ) AS window_remaining_secs
FROM event_announcements
WHERE event_id = $1::bigint",
                vec![event_id.into(), (settings.min_interval_seconds as f64).into()],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("announcement rate limit query returned no row".into()))?;

        let count_24h: i64 = row.try_get("", "count_24h")?;
        let cooldown_secs: i64 = row.try_get("", "cooldown_remaining_secs")?;
        let window_secs: i64 = row.try_get("", "window_remaining_secs")?;

        if count_24h >= i64::from(settings.max_per_event_24h) {
            let wait = window_secs.max(cooldown_secs).max(1) as u64;
            return Ok(RateLimitCheck::WindowCapExceeded {
                retry_after_seconds: wait,
            });
        }

        if settings.min_interval_seconds > 0 && cooldown_secs > 0 {
            return Ok(RateLimitCheck::CooldownExceeded {
                retry_after_seconds: cooldown_secs as u64,
            });
        }

        Ok(RateLimitCheck::Allowed)
    }

    /// Atomically insert an announcement and (when `send_email`) its `outbox_events` row
    /// WITHOUT issuing any `UPDATE` on `event_announcements` (`REVOKE UPDATE, DELETE` compliant).
    pub async fn insert_with_outbox_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        author_user_id: i64,
        audience: AnnouncementAudience,
        subject: &str,
        body_markdown: &str,
        send_email: bool,
    ) -> Result<(Self, Option<i64>), DbErr> {
        let next_row = tx
            .query_one_raw(stmt(
                "SELECT nextval(pg_get_serial_sequence('event_announcements', 'id'))::bigint AS next_id",
                vec![],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("nextval(event_announcements) returned no row".into()))?;
        let announcement_id: i64 = next_row.try_get("", "next_id")?;

        let outbox_id = if send_email {
            let bound_row = tx
                .query_one_raw(stmt(
                    "SELECT COALESCE(max(id), 0)::bigint AS upper_bound FROM event_participations WHERE event_id = $1::bigint",
                    vec![event_id.into()],
                ))
                .await?
                .ok_or_else(|| DbErr::Custom("upper_bound query returned no row".into()))?;
            let upper_bound: i64 = bound_row.try_get("", "upper_bound")?;

            let payload = serde_json::json!({
                "event_id": event_id,
                "announcement_id": announcement_id,
                "audience": audience.as_str(),
            });
            let dedupe_key = event_announcement_dedupe_key(announcement_id);
            let outbox_row = tx
                .query_one_raw(stmt(
                    r"INSERT INTO outbox_events (
    event_type, aggregate_type, aggregate_id, payload,
    fanout_upper_bound, dedupe_key, status, available_at
) VALUES (
    $1, $2, $3::bigint, $4,
    $5::bigint, $6, 'pending', now()
)
RETURNING id",
                    vec![
                        EVENT_ANNOUNCEMENT.into(),
                        AGGREGATE_EVENT_ANNOUNCEMENT.into(),
                        announcement_id.into(),
                        payload.into(),
                        upper_bound.into(),
                        dedupe_key.into(),
                    ],
                ))
                .await?
                .ok_or_else(|| DbErr::Custom("outbox insert returned no row".into()))?;
            Some(outbox_row.try_get::<i64>("", "id")?)
        } else {
            None
        };

        let pid = Uuid::new_v4();
        let inserted_row = tx
            .query_one_raw(stmt(
                r"INSERT INTO event_announcements (
    id, pid, event_id, author_user_id, audience,
    subject, body_markdown, email_dispatched, outbox_event_id, created_at
) OVERRIDING SYSTEM VALUE VALUES (
    $1::bigint, $2::uuid, $3::bigint, $4::bigint, $5,
    $6, $7, $8::boolean, $9::bigint, $10
)
RETURNING id, pid, event_id, author_user_id, audience, subject, body_markdown, email_dispatched, outbox_event_id, created_at",
                vec![
                    announcement_id.into(),
                    pid.into(),
                    event_id.into(),
                    author_user_id.into(),
                    audience.as_str().into(),
                    subject.into(),
                    body_markdown.into(),
                    send_email.into(),
                    outbox_id.into(),
                    Utc::now().fixed_offset().into(),
                ],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("event_announcements insert returned no row".into()))?;

        let model = model_from_query_result(&inserted_row)?;
        Ok((model, outbox_id))
    }

    /// Paginated announcement feed for admins or audience-scoped participants.
    pub async fn list_for_event_page<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        audiences: Option<&[AnnouncementAudience]>,
        page: u64,
        page_size: u64,
    ) -> Result<AnnouncementPage, DbErr> {
        let page = page.max(1);
        let page_size = page_size.clamp(1, 100);
        let offset = (page - 1) * page_size;

        let audience_filter: Vec<String> = audiences
            .map(|slice| slice.iter().map(|a| a.as_str().to_string()).collect())
            .unwrap_or_default();
        let filter_active = audiences.is_some();

        let count_row = db
            .query_one_raw(stmt(
                r"SELECT count(*)::bigint AS total
FROM event_announcements
WHERE event_id = $1::bigint
  AND (NOT $2::boolean OR audience = ANY($3::text[]))",
                vec![
                    event_id.into(),
                    filter_active.into(),
                    audience_filter.clone().into(),
                ],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("count query returned no row".into()))?;
        let total_items = count_row.try_get::<i64>("", "total")? as u64;

        let rows = db
            .query_all_raw(stmt(
                r"SELECT
    a.id, a.pid, a.event_id, a.author_user_id, a.audience,
    a.subject, a.body_markdown, a.email_dispatched, a.outbox_event_id, a.created_at,
    u.pid AS author_pid, u.name AS author_name
FROM event_announcements a
JOIN users u ON u.id = a.author_user_id
WHERE a.event_id = $1::bigint
  AND (NOT $2::boolean OR a.audience = ANY($3::text[]))
ORDER BY a.created_at DESC, a.id DESC
LIMIT $4::bigint OFFSET $5::bigint",
                vec![
                    event_id.into(),
                    filter_active.into(),
                    audience_filter.into(),
                    (page_size as i64).into(),
                    (offset as i64).into(),
                ],
            ))
            .await?;

        let mut items = Vec::with_capacity(rows.len());
        for r in &rows {
            items.push(AnnouncementWithAuthor {
                announcement: model_from_query_result(r)?,
                author_pid: r.try_get("", "author_pid")?,
                author_name: r.try_get("", "author_name")?,
            });
        }

        Ok(AnnouncementPage {
            items,
            total_items,
            page,
            page_size,
        })
    }

    /// Aggregate delivery status counts for a page of announcements in a single SQL query.
    /// Groups via `dedupe_key` (`event_announcement:<announcement_id>:<user_id>`) so counts
    /// survive `outbox_events` history pruning (`ON DELETE SET NULL`).
    pub async fn status_counts_for_announcements<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        announcement_ids: &[i64],
    ) -> Result<HashMap<i64, StatusCounts>, DbErr> {
        if announcement_ids.is_empty() {
            return Ok(HashMap::new());
        }

        let id_strings: Vec<String> = announcement_ids.iter().map(|id| id.to_string()).collect();
        let rows = db
            .query_all_raw(stmt(
                r"SELECT
    split_part(dedupe_key, ':', 2) AS ann_id_text,
    count(*)::bigint AS total,
    count(*) FILTER (WHERE status = 'pending')::bigint AS pending,
    count(*) FILTER (WHERE status = 'sending')::bigint AS sending,
    count(*) FILTER (WHERE status = 'sent')::bigint AS sent,
    count(*) FILTER (WHERE status = 'failed')::bigint AS failed,
    count(*) FILTER (WHERE status = 'skipped')::bigint AS skipped
FROM email_notifications
WHERE event_id = $1::bigint
  AND notification_type = 'event_announcement'
  AND split_part(dedupe_key, ':', 1) = 'event_announcement'
  AND split_part(dedupe_key, ':', 2) = ANY($2::text[])
GROUP BY split_part(dedupe_key, ':', 2)",
                vec![event_id.into(), id_strings.into()],
            ))
            .await?;

        let mut map = HashMap::with_capacity(rows.len());
        for r in &rows {
            let ann_id_text: String = r.try_get("", "ann_id_text")?;
            if let Ok(ann_id) = ann_id_text.parse::<i64>() {
                map.insert(
                    ann_id,
                    StatusCounts {
                        total: r.try_get("", "total")?,
                        pending: r.try_get("", "pending")?,
                        sending: r.try_get("", "sending")?,
                        sent: r.try_get("", "sent")?,
                        failed: r.try_get("", "failed")?,
                        skipped: r.try_get("", "skipped")?,
                    },
                );
            }
        }
        Ok(map)
    }
}

fn model_from_query_result(r: &sea_orm::QueryResult) -> Result<Model, DbErr> {
    Ok(Model {
        id: r.try_get("", "id")?,
        pid: r.try_get("", "pid")?,
        event_id: r.try_get("", "event_id")?,
        author_user_id: r.try_get("", "author_user_id")?,
        audience: r.try_get("", "audience")?,
        subject: r.try_get("", "subject")?,
        body_markdown: r.try_get("", "body_markdown")?,
        email_dispatched: r.try_get("", "email_dispatched")?,
        outbox_event_id: r.try_get("", "outbox_event_id")?,
        created_at: r.try_get("", "created_at")?,
    })
}

/// Convert a DB constraint error into an `AppError` if needed by callers.
#[must_use]
pub fn is_constraint_err(err: &DbErr) -> Option<AppError> {
    let _ = err;
    None
}
