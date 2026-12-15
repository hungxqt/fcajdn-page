//! Admin notification API (design 8.8): per-event delivery summary (#43), the email list (#44) and
//! the retry of a failed email (#45). Every function checks the admin policy itself.

use std::collections::HashMap;

use loco_rs::{
    app::AppContext, controller::views::pagination::PagerMeta, model::query::PageResponse,
};
use sea_orm::{
    sea_query::{Expr, NullOrdering},
    ColumnTrait, EntityTrait, Order, QueryFilter, QueryOrder, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::{
        invalid_sort, reject_cursor_with_explicit_page, CursorScope, PageParams, TimeIdCursor,
    },
    models::{
        _entities::{email_notifications, events, outbox_events},
        email_notifications::{
            EmailNotificationType, EmailStatus, Model as Email, TYPE_EVENT_PUBLISHED,
        },
        outbox_events::event_published_dedupe_key,
    },
    services::{
        email_notifications as emails, fetch_cursor_page, fetch_page,
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::common::{CursorPageMeta, ListMeta},
};

fn require_admin(actor: &Actor) -> Result<(), AppError> {
    if actor.is_admin() {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// A path id that is not a UUID cannot name anything: `404`, never `400`.
fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// Email counts of one event by status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusCounts {
    pub total: i64,
    pub pending: i64,
    pub sending: i64,
    pub sent: i64,
    pub failed: i64,
    pub skipped: i64,
}

/// Data of #43.
#[derive(Debug, Clone)]
pub struct EventSummary {
    pub event_pid: Uuid,
    /// `None` for an event that was never published (no outbox row).
    pub outbox: Option<outbox_events::Model>,
    pub counts: StatusCounts,
}

/// `GET /admin/events/{id}/notification-summary` (#43): `event_published` fan-out delivery
/// summary (excludes transactional `attendee_application_*` rows). Drafts are fine for admins.
///
/// # Errors
/// `forbidden`, `not_found` (unknown or malformed id), database errors.
pub async fn event_summary(
    ctx: &AppContext,
    actor: &Actor,
    event_id: &str,
) -> Result<EventSummary, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(event_id)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let outbox = outbox_events::Entity::find()
        .filter(outbox_events::Column::DedupeKey.eq(event_published_dedupe_key(event.id)))
        .one(&ctx.db)
        .await?;
    let grouped: Vec<(String, i64)> = email_notifications::Entity::find()
        .select_only()
        .column(email_notifications::Column::Status)
        .column_as(email_notifications::Column::Id.count(), "n")
        .filter(email_notifications::Column::EventId.eq(event.id))
        .filter(email_notifications::Column::NotificationType.eq(TYPE_EVENT_PUBLISHED))
        .group_by(email_notifications::Column::Status)
        .into_tuple()
        .all(&ctx.db)
        .await?;
    let mut counts = StatusCounts::default();
    for (status, n) in grouped {
        counts.total += n;
        match status.parse::<EmailStatus>()? {
            EmailStatus::Pending => counts.pending = n,
            EmailStatus::Sending => counts.sending = n,
            EmailStatus::Sent => counts.sent = n,
            EmailStatus::Failed => counts.failed = n,
            EmailStatus::Skipped => counts.skipped = n,
        }
    }
    Ok(EventSummary {
        event_pid: pid,
        outbox,
        counts,
    })
}

/// `sort` of the email list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmailSort {
    #[default]
    CreatedAtDesc,
    FailedAtDesc,
}

impl EmailSort {
    /// `-created_at` (default) or `-failed_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("-created_at") => Ok(Self::CreatedAtDesc),
            Some("-failed_at") => Ok(Self::FailedAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Status filter for `API-47`: omitted defaults to `failed` (backward compatibility); explicit
/// `all` matches every status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailStatusFilter {
    All,
    Specific(EmailStatus),
}

/// Filters of #44 (`API-47`), parsed.
#[derive(Debug, Clone)]
pub struct EmailFilter {
    pub status: EmailStatusFilter,
    pub notification_type: Option<EmailNotificationType>,
    pub event_id: Option<Uuid>,
    pub sort: EmailSort,
}

impl EmailFilter {
    /// Parse the raw query values. `status` defaults to `failed`; `status=all` selects all.
    ///
    /// # Errors
    /// `validation_failed` on `status`, `notification_type`, `event_id` (not a UUID) or `sort`.
    pub fn parse(
        status: Option<&str>,
        notification_type: Option<&str>,
        event_id: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = match status {
            None => EmailStatusFilter::Specific(EmailStatus::Failed),
            Some("all") => EmailStatusFilter::All,
            Some(raw) => EmailStatusFilter::Specific(raw.parse::<EmailStatus>().map_err(|_| {
                AppError::validation("status", "invalid_status", "The status value is invalid.")
            })?),
        };
        let notification_type = notification_type
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|raw| {
                raw.parse::<EmailNotificationType>().map_err(|_| {
                    AppError::validation(
                        "notification_type",
                        "invalid_notification_type",
                        "The notification_type value is invalid.",
                    )
                })
            })
            .transpose()?;
        let event_id = event_id
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|_| {
                    AppError::validation(
                        "event_id",
                        "invalid_event_id",
                        "The event_id value is invalid.",
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            status,
            notification_type,
            event_id,
            sort: EmailSort::parse(sort)?,
        })
    }
}

/// `(pid, title)` of an email's event.
pub type EventRef = (Uuid, String);

/// A page of emails with their events, batch-loaded (one query for the whole page).
pub struct EmailPage {
    pub page: PageResponse<Email>,
    pub events: HashMap<i64, EventRef>,
}

/// Keyset or offset page of emails with batch-loaded event references (`API-47`).
pub struct EmailCursorPage {
    pub rows: Vec<Email>,
    pub meta: ListMeta,
    pub next_cursor: Option<String>,
    pub events: HashMap<i64, EventRef>,
}

fn encode_email_cursor(email: &Email, sort: EmailSort) -> Option<String> {
    let (scope, ts) = match sort {
        EmailSort::CreatedAtDesc => (CursorScope::EmailCreatedAt, email.created_at.to_utc()),
        EmailSort::FailedAtDesc => (CursorScope::EmailFailedAt, email.failed_at?.to_utc()),
    };
    Some(
        TimeIdCursor {
            scope,
            timestamp: ts,
            id: email.id,
        }
        .encode(),
    )
}

/// `GET /admin/email-notifications`.
///
/// # Errors
/// `forbidden`, database errors.
pub async fn list_emails(
    ctx: &AppContext,
    actor: &Actor,
    filter: &EmailFilter,
    page: &PageParams,
) -> Result<EmailPage, AppError> {
    let res = list_emails_with_cursor(ctx, actor, filter, page, None).await?;
    let meta = match res.meta {
        ListMeta::Page(m) => PagerMeta {
            page: m.page,
            page_size: m.page_size,
            total_pages: m.total_pages,
            total_items: m.total_items,
        },
        ListMeta::Cursor(c) => PagerMeta {
            page: page.page,
            page_size: c.page_size,
            total_pages: 0,
            total_items: 0,
        },
    };
    Ok(EmailPage {
        page: PageResponse {
            page: res.rows,
            meta,
        },
        events: res.events,
    })
}

/// `GET /admin/email-notifications` (`API-47`) supporting optional keyset `cursor` (skipping `COUNT(*)`).
///
/// # Errors
/// `forbidden`, `validation_failed`, database errors.
pub async fn list_emails_with_cursor(
    ctx: &AppContext,
    actor: &Actor,
    filter: &EmailFilter,
    page: &PageParams,
    cursor: Option<&str>,
) -> Result<EmailCursorPage, AppError> {
    require_admin(actor)?;
    let trimmed_cursor = cursor.map(str::trim).filter(|s| !s.is_empty());
    reject_cursor_with_explicit_page(trimmed_cursor, page.page)?;

    let decoded_cursor = if let Some(raw) = trimmed_cursor {
        let scope = match filter.sort {
            EmailSort::CreatedAtDesc => CursorScope::EmailCreatedAt,
            EmailSort::FailedAtDesc => {
                if filter.status != EmailStatusFilter::Specific(EmailStatus::Failed) {
                    return Err(AppError::validation(
                        "cursor",
                        "cursor_unsupported_for_sort",
                        "Cursor cho sort=-failed_at chỉ hỗ trợ khi status=failed.",
                    ));
                }
                CursorScope::EmailFailedAt
            }
        };
        Some(TimeIdCursor::decode(raw, scope)?)
    } else {
        None
    };

    let mut select = email_notifications::Entity::find();
    if let EmailStatusFilter::Specific(st) = filter.status {
        select = select.filter(email_notifications::Column::Status.eq(st.as_str()));
    }
    if let Some(nt) = filter.notification_type {
        select = select.filter(email_notifications::Column::NotificationType.eq(nt.as_str()));
    }
    if let Some(pid) = filter.event_id {
        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(pid))
            .one(&ctx.db)
            .await?;
        let Some(event) = event else {
            let meta = if decoded_cursor.is_some() {
                ListMeta::Cursor(CursorPageMeta {
                    page_size: page.page_size,
                    has_more: false,
                })
            } else {
                ListMeta::from(PagerMeta {
                    page: page.page,
                    page_size: page.page_size,
                    total_pages: 0,
                    total_items: 0,
                })
            };
            return Ok(EmailCursorPage {
                rows: Vec::new(),
                meta,
                next_cursor: None,
                events: HashMap::new(),
            });
        };
        select = select.filter(email_notifications::Column::EventId.eq(event.id));
    }

    if let Some(cur) = decoded_cursor {
        let pred = match filter.sort {
            EmailSort::CreatedAtDesc => Expr::cust_with_values(
                r#"("email_notifications"."created_at", "email_notifications"."id") < ($1, $2)"#,
                [
                    sea_orm::Value::from(cur.timestamp.fixed_offset()),
                    sea_orm::Value::from(cur.id),
                ],
            ),
            EmailSort::FailedAtDesc => Expr::cust_with_values(
                r#"("email_notifications"."failed_at", "email_notifications"."id") < ($1, $2)"#,
                [
                    sea_orm::Value::from(cur.timestamp.fixed_offset()),
                    sea_orm::Value::from(cur.id),
                ],
            ),
        };
        select = select.filter(pred);
    }

    let select = match filter.sort {
        EmailSort::CreatedAtDesc => select
            .order_by_desc(email_notifications::Column::CreatedAt)
            .order_by_desc(email_notifications::Column::Id),
        EmailSort::FailedAtDesc => select
            .order_by_with_nulls(
                email_notifications::Column::FailedAt,
                Order::Desc,
                NullOrdering::Last,
            )
            .order_by_desc(email_notifications::Column::Id),
    };

    let (rows, meta, next_cursor) = if decoded_cursor.is_some() {
        let (rows, cmeta, next_cursor) =
            fetch_cursor_page(&ctx.db, select, page.page_size, |last| {
                encode_email_cursor(last, filter.sort)
            })
            .await?;
        (rows, ListMeta::Cursor(cmeta), next_cursor)
    } else {
        let fetched = fetch_page(&ctx.db, select, page).await?;
        let offset_rows = page.page.saturating_sub(1).saturating_mul(page.page_size);
        let seen = offset_rows.saturating_add(u64::try_from(fetched.page.len()).unwrap_or(0));
        let next_cursor = if seen < fetched.meta.total_items {
            fetched
                .page
                .last()
                .and_then(|last| encode_email_cursor(last, filter.sort))
        } else {
            None
        };
        (fetched.page, ListMeta::from(fetched.meta), next_cursor)
    };

    let mut ids: Vec<i64> = rows.iter().filter_map(|e| e.event_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let events = if ids.is_empty() {
        HashMap::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|e| (e.id, (e.pid, e.title)))
            .collect()
    };
    Ok(EmailCursorPage {
        rows,
        meta,
        next_cursor,
        events,
    })
}

/// `POST /admin/email-notifications/{id}/retry`: the reset row (`pending`, see
/// [`emails::admin_retry`]) with its event.
///
/// # Errors
/// `forbidden`, `not_found` (unknown or malformed id), `invalid_state_transition` (not `failed`).
pub async fn retry(
    ctx: &AppContext,
    actor: &Actor,
    id: &str,
) -> Result<(Email, Option<EventRef>), AppError> {
    require_admin(actor)?;
    let row = emails::admin_retry(ctx, parse_pid(id)?).await?;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "admin:notifications",
        EventAudience::AdminOnly,
    );
    let event = match row.event_id {
        Some(event_id) => events::Entity::find_by_id(event_id)
            .one(&ctx.db)
            .await?
            .map(|e| (e.pid, e.title)),
        None => None,
    };
    Ok((row, event))
}
