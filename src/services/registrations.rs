//! Registration write side (design 6.11, 9.6, 9.7): register (#32) and cancel (#16).
//!
//! Lock order (5.6): event `FOR UPDATE`, then the registration row. Users are not locked here;
//! the `CurrentUser` extractor already guaranteed an active, verified account. The counter on
//! `events` only ever changes through a SQL expression under the event lock.

use std::{collections::HashMap, str::FromStr};

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait,
    DatabaseTransaction, EntityTrait, ExprTrait, IntoActiveModel, JoinType, QueryFilter,
    QueryOrder, QuerySelect, RelationTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::{
        _entities::{event_registrations::Relation as RegistrationRelation, users},
        event_registrations::{self, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, fetch_page},
};

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// `errors.reason` for an event that is not (or no longer) open.
const fn not_open_reason(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Cancelled => "cancelled",
        EventStatus::Completed => "completed",
        EventStatus::Draft | EventStatus::Published => "registration_closed",
    }
}

/// `registered_count = registered_count + 1` as a SQL expression (never a value read earlier).
/// The increment keeps the `event_full` safety net of the CHECK constraint
/// (`ck_events_registered_count_range`, mapped by `AppError::from`).
async fn bump_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).add(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .exec(tx)
        .await?;
    Ok(())
}

/// The decrement is guarded: it never goes below 0. Zero rows updated means the counter drifted
/// from the registrations, which is a bug (19.3), so it is an `Internal` error (error-level log,
/// 500) and not a misleading `event_full` (review-a MINOR-1).
async fn drop_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::RegisteredCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "registered_count underflow on event id {event_id}"
        )));
    }
    Ok(())
}

/// Register the actor for a published event (design 6.11, 9.6). Any role may register.
///
/// # Errors
/// `not_found` (unknown, malformed or draft event), `event_not_open_for_registration`,
/// `already_registered`, `event_full`, `service_unavailable`, database errors.
pub async fn register(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<(event_registrations::Model, events::Model), AppError> {
    let pid = parse_pid(event_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    // 1. Event row lock.
    let mut event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    // 2. Status and window.
    match status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: not_open_reason(status),
            });
        }
        EventStatus::Published => {}
    }
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(status),
        });
    }
    // 3. Existing registration of the actor.
    let existing = event_registrations::Model::find_for_update(&tx, event.id, actor.id).await?;
    if let Some(existing) = &existing {
        if existing.status_enum()? == RegistrationStatus::Registered {
            return Err(AppError::AlreadyRegistered {
                registration_id: Some(existing.pid),
            });
        }
    }
    // 4. Capacity.
    if event.registered_count >= event.capacity {
        return Err(AppError::EventFull);
    }
    // 5. Insert or reactivate (same pid). `None` means it is registered after all.
    let registration = event_registrations::Model::upsert_registered(&tx, event.id, actor.id)
        .await?
        .ok_or(AppError::AlreadyRegistered {
            registration_id: existing.map(|r| r.pid),
        })?;
    // 6. Counter.
    bump_counter(&tx, event.id).await?;
    tx.commit().await?;
    event.registered_count += 1;
    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        "registered for event"
    );
    Ok((registration, event))
}

/// Cancel the actor's own registration (design 9.7). Cancelling twice is a 200 with no change.
///
/// # Errors
/// `not_found` (unknown, malformed or somebody else's registration),
/// `event_not_open_for_registration`, `cancellation_window_closed`, `service_unavailable`,
/// database errors; `internal_server_error` when the counter has drifted.
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_registrations::Model, events::Model), AppError> {
    let pid = parse_pid(registration_pid)?;
    // 1. Ownership pre-read, no lock. Everything below uses ids taken from this row.
    let owned = event_registrations::Model::find_own_by_pid(&ctx.db, pid, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    // 2. Event lock first (by id), then the registration.
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    let registration = event_registrations::Model::find_by_pid_for_update(&tx, owned.pid)
        .await?
        .filter(|r| r.user_id == actor.id)
        .ok_or(AppError::NotFound)?;
    // 3. Already cancelled: unchanged.
    if registration.status_enum()? == RegistrationStatus::Cancelled {
        return Ok((registration, event));
    }
    // 4. Event state.
    let status = event.status_enum()?;
    if matches!(status, EventStatus::Cancelled | EventStatus::Completed) {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(status),
        });
    }
    // 5. Window.
    let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::CancellationWindowClosed);
    }
    // 6. Cancel and decrement.
    let mut am = registration.into_active_model();
    am.status = Set(RegistrationStatus::Cancelled.as_str().to_string());
    am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    let registration = am.update(&tx).await?;
    drop_counter(&tx, event.id).await?;
    tx.commit().await?;
    event.registered_count -= 1;
    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        "registration cancelled"
    );
    Ok((registration, event))
}

// ---------------------------------------------------------------------------------------------
// Read side (#14, #15, #31). No locks.
// ---------------------------------------------------------------------------------------------

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
}

fn parse_status(raw: Option<&str>) -> Result<Option<RegistrationStatus>, AppError> {
    raw.map(|v| RegistrationStatus::from_str(v).map_err(|_| invalid_status()))
        .transpose()
}

/// `time` of `GET /me/registrations`, relative to the event start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeFilter {
    /// `event.starts_at >= now`
    Upcoming,
    /// `event.starts_at < now`
    Past,
    #[default]
    All,
}

/// `sort` of `GET /me/registrations`; `id` is the tiebreak in the same direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MySort {
    RegisteredAtAsc,
    #[default]
    RegisteredAtDesc,
    EventStartsAtAsc,
    EventStartsAtDesc,
}

/// Parsed filter of `GET /me/registrations`.
#[derive(Debug, Default)]
pub struct MyRegistrationFilter {
    pub status: Option<RegistrationStatus>,
    pub time: TimeFilter,
    pub sort: MySort,
}

impl MyRegistrationFilter {
    /// # Errors
    /// `validation_failed` with `invalid_status`, `invalid_time` or `invalid_sort`.
    pub fn parse(
        status: Option<&str>,
        time: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = parse_status(status)?;
        let time = match time {
            None | Some("all") => TimeFilter::All,
            Some("upcoming") => TimeFilter::Upcoming,
            Some("past") => TimeFilter::Past,
            Some(_) => {
                return Err(AppError::validation(
                    "time",
                    "invalid_time",
                    "Giá trị time không hợp lệ.",
                ))
            }
        };
        let sort = match sort {
            None | Some("-registered_at") => MySort::RegisteredAtDesc,
            Some("registered_at") => MySort::RegisteredAtAsc,
            Some("event_starts_at") => MySort::EventStartsAtAsc,
            Some("-event_starts_at") => MySort::EventStartsAtDesc,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self { status, time, sort })
    }
}

/// Parsed filter of `GET /events/{id}/registrations`.
#[derive(Debug)]
pub struct AttendeeFilter {
    pub status: RegistrationStatus,
    /// `true` for `-registered_at`.
    pub descending: bool,
}

impl AttendeeFilter {
    /// `status` defaults to `registered`, `sort` to `registered_at` (ascending).
    ///
    /// # Errors
    /// `validation_failed` with `invalid_status` or `invalid_sort`.
    pub fn parse(status: Option<&str>, sort: Option<&str>) -> Result<Self, AppError> {
        let status = parse_status(status)?.unwrap_or(RegistrationStatus::Registered);
        let descending = match sort {
            None | Some("registered_at") => false,
            Some("-registered_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self { status, descending })
    }
}

/// `GET /me/registrations` (#14): the caller's registrations with their events (one extra query
/// for the events of the page, no N+1).
///
/// # Errors
/// Database errors.
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
    filter: MyRegistrationFilter,
    page: &PageParams,
) -> Result<PageResponse<(event_registrations::Model, events::Model)>, AppError> {
    let mut select = event_registrations::Entity::find()
        .join(JoinType::InnerJoin, RegistrationRelation::Events.def())
        .filter(event_registrations::Column::UserId.eq(actor.id));
    if let Some(status) = filter.status {
        select = select.filter(event_registrations::Column::Status.eq(status.as_str()));
    }
    let now = Utc::now().fixed_offset();
    match filter.time {
        TimeFilter::Upcoming => select = select.filter(events::Column::StartsAt.gte(now)),
        TimeFilter::Past => select = select.filter(events::Column::StartsAt.lt(now)),
        TimeFilter::All => {}
    }
    let select = match filter.sort {
        MySort::RegisteredAtAsc => select
            .order_by_asc(event_registrations::Column::RegisteredAt)
            .order_by_asc(event_registrations::Column::Id),
        MySort::RegisteredAtDesc => select
            .order_by_desc(event_registrations::Column::RegisteredAt)
            .order_by_desc(event_registrations::Column::Id),
        MySort::EventStartsAtAsc => select
            .order_by_asc(events::Column::StartsAt)
            .order_by_asc(event_registrations::Column::Id),
        MySort::EventStartsAtDesc => select
            .order_by_desc(events::Column::StartsAt)
            .order_by_desc(event_registrations::Column::Id),
    };
    let fetched = fetch_page(&ctx.db, select, page).await?;
    let mut ids: Vec<i64> = fetched.page.iter().map(|r| r.event_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let by_id: HashMap<i64, events::Model> = if ids.is_empty() {
        HashMap::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect()
    };
    let mut rows = Vec::with_capacity(fetched.page.len());
    for reg in fetched.page {
        // The FK guarantees the event.
        let event = by_id
            .get(&reg.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        rows.push((reg, event));
    }
    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// `GET /me/registrations/{id}` (#15). Foreign, unknown and malformed ids are all `not_found`.
///
/// # Errors
/// `not_found`, database errors.
pub async fn get_mine(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<(event_registrations::Model, events::Model), AppError> {
    let pid = parse_pid(pid)?;
    let reg = event_registrations::Model::find_own_by_pid(&ctx.db, pid, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let event = events::Entity::find_by_id(reg.event_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    Ok((reg, event))
}

/// `GET /events/{id}/registrations` (#31). `can_manage` comes from the viewer's current row
/// (as #25). An event the viewer cannot see is `404`, one they see but do not manage is `403`.
///
/// # Errors
/// `not_found`, `forbidden`, database errors.
pub async fn list_attendees(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<PageResponse<AttendeeRow>, AppError> {
    let pid = parse_pid(event_pid)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let can_manage =
        policies::can_manage_event(actor.id, actor.role, actor.status, event.speaker_id);
    if !policies::can_view_event(event.status_enum()?, can_manage) {
        return Err(AppError::NotFound);
    }
    if !policies::can_view_attendees(can_manage) {
        return Err(AppError::Forbidden);
    }
    let select = event_registrations::Entity::find()
        .filter(event_registrations::Column::EventId.eq(event.id))
        .filter(event_registrations::Column::Status.eq(filter.status.as_str()));
    let select = if filter.descending {
        select
            .order_by_desc(event_registrations::Column::RegisteredAt)
            .order_by_desc(event_registrations::Column::Id)
    } else {
        select
            .order_by_asc(event_registrations::Column::RegisteredAt)
            .order_by_asc(event_registrations::Column::Id)
    };
    let fetched = fetch_page(&ctx.db, select, page).await?;
    let mut ids: Vec<i64> = fetched.page.iter().map(|r| r.user_id).collect();
    ids.sort_unstable();
    ids.dedup();
    let attendees: HashMap<i64, users::Model> = if ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect()
    };
    // 7.10: the service decides who sees the email; callers never get it for a non-admin.
    let show_email = policies::can_view_attendee_email(actor.role);
    let mut rows = Vec::with_capacity(fetched.page.len());
    for reg in fetched.page {
        let user = attendees
            .get(&reg.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
        rows.push(AttendeeRow {
            registration: reg,
            attendee_pid: user.pid,
            name: user.name,
            email: show_email.then_some(user.email),
        });
    }
    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// One attendee of #31. `email` is `Some` only when the actor may see it (`can_view_attendee_email`).
#[derive(Debug, Clone)]
pub struct AttendeeRow {
    pub registration: event_registrations::Model,
    pub attendee_pid: Uuid,
    pub name: String,
    pub email: Option<String>,
}

/// The viewer's own registration for an event, any status (R8).
///
/// # Errors
/// Database errors.
pub async fn find_for_viewer<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<Option<event_registrations::Model>, AppError> {
    Ok(event_registrations::Entity::find()
        .filter(event_registrations::Column::EventId.eq(event_id))
        .filter(event_registrations::Column::UserId.eq(user_id))
        .one(db)
        .await?)
}
