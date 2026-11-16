//! Admin notification API (design 8.8): per-event delivery summary (#43), the email list (#44) and
//! the retry of a failed email (#45). Every function checks the admin policy itself.

use std::collections::HashMap;

use loco_rs::{
    app::AppContext, controller::views::pagination::PagerMeta, model::query::PageResponse,
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::{
        _entities::{email_notifications, events, outbox_events},
        email_notifications::{EmailStatus, Model as Email, TYPE_EVENT_PUBLISHED},
        outbox_events::event_published_dedupe_key,
    },
    services::{email_notifications as emails, fetch_page},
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

/// Filters of #44, parsed.
#[derive(Debug, Clone)]
pub struct EmailFilter {
    pub status: EmailStatus,
    pub event_id: Option<Uuid>,
    pub sort: EmailSort,
}

impl EmailFilter {
    /// Parse the raw query values. `status` defaults to `failed`.
    ///
    /// # Errors
    /// `validation_failed` on `status`, `event_id` (not a UUID) or `sort`.
    pub fn parse(
        status: Option<&str>,
        event_id: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = match status {
            None => EmailStatus::Failed,
            Some(raw) => raw.parse::<EmailStatus>().map_err(|_| {
                AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
            })?,
        };
        let event_id = event_id
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|_| {
                    AppError::validation(
                        "event_id",
                        "invalid_event_id",
                        "Giá trị event_id không hợp lệ.",
                    )
                })
            })
            .transpose()?;
        Ok(Self {
            status,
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
    require_admin(actor)?;
    let mut select = email_notifications::Entity::find()
        .filter(email_notifications::Column::Status.eq(filter.status.as_str()));
    if let Some(pid) = filter.event_id {
        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(pid))
            .one(&ctx.db)
            .await?;
        let Some(event) = event else {
            // An unknown event has no emails.
            return Ok(EmailPage {
                page: PageResponse {
                    page: Vec::new(),
                    meta: PagerMeta {
                        page: page.page,
                        page_size: page.page_size,
                        total_pages: 0,
                        total_items: 0,
                    },
                },
                events: HashMap::new(),
            });
        };
        select = select.filter(email_notifications::Column::EventId.eq(event.id));
    }
    let select = match filter.sort {
        EmailSort::CreatedAtDesc => select
            .order_by_desc(email_notifications::Column::CreatedAt)
            .order_by_desc(email_notifications::Column::Id),
        EmailSort::FailedAtDesc => select
            .order_by_desc(email_notifications::Column::FailedAt)
            .order_by_desc(email_notifications::Column::Id),
    };
    let page = fetch_page(&ctx.db, select, page).await?;
    let mut ids: Vec<i64> = page.page.iter().filter_map(|e| e.event_id).collect();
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
    Ok(EmailPage { page, events })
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
    let event = match row.event_id {
        Some(event_id) => events::Entity::find_by_id(event_id)
            .one(&ctx.db)
            .await?
            .map(|e| (e.pid, e.title)),
        None => None,
    };
    Ok((row, event))
}
