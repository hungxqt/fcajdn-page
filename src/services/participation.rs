//! Attendee participation service (design 6.11, 9.6, 9.7): register and cancel.
//!
//! Lock order (5.6): event `FOR UPDATE`, then `event_participations` rows for `(event_id, user_id)`.
//! Exclusivity checks occur under lock before capacity check. Re-registration reactivates
//! an existing cancelled attendee record or inserts a new record.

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
        _entities::{
            event_participations::{self, Relation as ParticipationRelation},
            users,
        },
        event_participations::{ParticipationType, RegistrationStatus},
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

/// `registered_count = registered_count + 1` as a SQL expression.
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

/// The decrement is guarded: it never goes below 0.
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

/// Register the actor as an attendee for a published event.
///
/// Lock order: `events FOR UPDATE` -> `event_participations FOR UPDATE`.
/// Exclusivity check runs before capacity check.
pub async fn register(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let pid = parse_pid(event_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. Lock event row
    let mut event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;

    // 2. Validate status and registration window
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

    // 3. Lock all participations for (event_id, user_id)
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .order_by_asc(event_participations::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    // 4. Exclusivity & duplicate check
    for p in &participations {
        match (p.participation_type.as_str(), p.status.as_str()) {
            ("attendee", "registered") => {
                return Err(AppError::AlreadyRegistered {
                    registration_id: Some(p.pid),
                });
            }
            ("speaker", "pending" | "approved") => {
                return Err(AppError::ParticipationConflict);
            }
            _ => {}
        }
    }

    // 5. Capacity check
    if event.registered_count >= event.capacity {
        return Err(AppError::EventFull);
    }

    // 6. Explicit Reactivation or New Insert (NO generic ON CONFLICT)
    let cancelled_attendee = participations
        .into_iter()
        .find(|p| p.participation_type == "attendee" && p.status == "cancelled");

    let registration = if let Some(cancelled) = cancelled_attendee {
        let mut am = cancelled.into_active_model();
        am.status = Set(RegistrationStatus::Registered.as_str().to_string());
        am.registered_at = Set(Utc::now().fixed_offset());
        am.cancelled_at = Set(None);
        am.updated_at = Set(Utc::now().fixed_offset());
        am.update(&tx).await?
    } else {
        let new_model = event_participations::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event.id),
            user_id: Set(actor.id),
            participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
            status: Set(RegistrationStatus::Registered.as_str().to_string()),
            registered_at: Set(Utc::now().fixed_offset()),
            cancelled_at: Set(None),
            ..Default::default()
        };
        new_model.insert(&tx).await?
    };

    // 7. Atomic counter increment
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

/// Cancel the actor's own attendee registration.
///
/// Pre-reads ownership (`participation_type = 'attendee'`). Cancelling twice is 200 idempotent.
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let pid = parse_pid(registration_pid)?;

    // 1. Pre-read attendee-only record
    let owned = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    // 2. Event lock first (by id), then participation
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;

    let registration = event_participations::Entity::find_by_id(owned.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .filter(|r| r.user_id == actor.id && r.participation_type == "attendee")
        .ok_or(AppError::NotFound)?;

    // 3. Idempotent return if already cancelled
    if registration.status == RegistrationStatus::Cancelled.as_str() {
        return Ok((registration, event));
    }

    // 4. Validate event status
    let status = event.status_enum()?;
    if matches!(status, EventStatus::Cancelled | EventStatus::Completed) {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(status),
        });
    }

    // 5. Validate cancellation deadline
    let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
    if Utc::now() >= deadline {
        return Err(AppError::CancellationWindowClosed);
    }

    // 6. Cancel and decrement counter
    let mut am = registration.into_active_model();
    am.status = Set(RegistrationStatus::Cancelled.as_str().to_string());
    am.cancelled_at = Set(Some(Utc::now().fixed_offset()));
    am.updated_at = Set(Utc::now().fixed_offset());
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
    Upcoming,
    Past,
    #[default]
    All,
}

/// `sort` of `GET /me/registrations`.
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

/// Parsed filter of attendee lists.
#[derive(Debug)]
pub struct AttendeeFilter {
    pub status: RegistrationStatus,
    pub descending: bool,
}

impl AttendeeFilter {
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

/// `GET /me/registrations`: caller's attendee registrations.
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
    filter: MyRegistrationFilter,
    page: &PageParams,
) -> Result<PageResponse<(event_participations::Model, events::Model)>, AppError> {
    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .filter(event_participations::Column::UserId.eq(actor.id));

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status.as_str()));
    }
    let now = Utc::now().fixed_offset();
    match filter.time {
        TimeFilter::Upcoming => select = select.filter(events::Column::StartsAt.gte(now)),
        TimeFilter::Past => select = select.filter(events::Column::StartsAt.lt(now)),
        TimeFilter::All => {}
    }
    let select = match filter.sort {
        MySort::RegisteredAtAsc => select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id),
        MySort::RegisteredAtDesc => select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id),
        MySort::EventStartsAtAsc => select
            .order_by_asc(events::Column::StartsAt)
            .order_by_asc(event_participations::Column::Id),
        MySort::EventStartsAtDesc => select
            .order_by_desc(events::Column::StartsAt)
            .order_by_desc(event_participations::Column::Id),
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

/// `GET /me/registrations/{id}`: caller's own attendee registration.
pub async fn get_mine(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let pid = parse_pid(pid)?;
    let reg = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let event = events::Entity::find_by_id(reg.event_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    Ok((reg, event))
}

/// One attendee of the admin attendee list.
#[derive(Debug, Clone)]
pub struct AttendeeRow {
    pub registration: event_participations::Model,
    pub attendee_pid: Uuid,
    pub name: String,
    pub email: Option<String>,
}

/// List attendees of an event (admin only).
pub async fn list_attendees(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<PageResponse<AttendeeRow>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let pid = parse_pid(event_pid)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let select = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

    let select = if filter.descending {
        select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id)
    } else {
        select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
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
    let show_email = policies::can_view_attendees(actor.role);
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

/// The viewer's own attendee registration for an event.
pub async fn find_for_viewer<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<Option<event_participations::Model>, AppError> {
    Ok(event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .one(db)
        .await?)
}
