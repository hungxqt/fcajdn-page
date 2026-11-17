//! Waiting list service (design 2.3.5, 6.11.10, 8.21, 9.13; v1.7, ADR-032).
//!
//! A `waitlisted` attendee row never consumes capacity and never sees `online_url`. Promotion
//! (`waitlisted -> pending`) is not a seat: only API-50 (`participation::approve`) increments
//! `events.registered_count`, and it rechecks capacity.
//!
//! Global lock order (5.6): `events FOR UPDATE` -> `event_participations` (ascending id) ->
//! `attendee_applications` -> `users FOR SHARE` (ascending id) -> inserts -> outbox insert (leaf).
//! Every write to a waiting-list row holds `events FOR UPDATE` first, so the unlocked
//! `JOIN users` used to evaluate `users.status = 'active'` (READ COMMITTED) is safe.

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, JoinType, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, RelationTrait, Select, Statement,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{ilike_pattern, invalid_sort, PageParams},
    models::{
        _entities::{
            attendee_applications,
            event_participations::{self, Relation as ParticipationRelation},
            users,
        },
        attendee_applications::{
            Model as AttendeeAppModel, SOURCE_TYPE_DIRECT, SOURCE_TYPE_SPEAKER_FALLBACK,
        },
        email_notifications::ApplicationDecision,
        event_participations::{effective_attendee_status, ParticipationType, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{
        begin_locking_tx, fetch_page, outbox,
        participation::{
            self, guarded_transition_attendee, lock_application_for_review, normalize_reason,
            normalize_required_review_note, not_open_reason, AdminApplicationRow,
        },
    },
    settings::{AppSettings, RegistrationSettings, WaitlistSettings},
};

/// `waitlist.promoted` payload `promoted_mode` values (design 10.18).
pub const MODE_AUTO_FIFO: &str = "auto_fifo";
pub const MODE_ADMIN_FIFO: &str = "admin_fifo";
pub const MODE_ADMIN_OVERRIDE: &str = "admin_override";

/// Max length of the `q` filter of API-66.
pub const SEARCH_MAX_LENGTH: usize = 100;

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn to_i64(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

// ---------------------------------------------------------------------------------------------
// Counters & FIFO position (D2, D7, D9)
// ---------------------------------------------------------------------------------------------

/// Attendee rows of an event in `status` whose user is `active` (plain join, no user lock).
fn attendee_rows_of_active_users(
    event_id: i64,
    status: RegistrationStatus,
) -> Select<event_participations::Entity> {
    event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(status.as_str()))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
}

/// `eligible_waitlist_count`: attendee `waitlisted` rows of the event whose user is `active`
/// (D2). Read under `events FOR UPDATE`, without locking `users`.
///
/// # Errors
/// A database error.
pub async fn eligible_waitlist_count<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<i64, AppError> {
    Ok(to_i64(
        attendee_rows_of_active_users(event_id, RegistrationStatus::Waitlisted)
            .count(db)
            .await?,
    ))
}

/// `active_pending_count`: attendee `pending` rows of the event whose user is `active` (D1).
///
/// # Errors
/// A database error.
pub async fn active_pending_count<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<i64, AppError> {
    Ok(to_i64(
        attendee_rows_of_active_users(event_id, RegistrationStatus::Pending)
            .count(db)
            .await?,
    ))
}

/// `active_pending_count` for several events at once.
async fn active_pending_counts_for_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::EventId)
        .column_as(event_participations::Column::Id.count(), "cnt")
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Pending.as_str()))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .group_by(event_participations::Column::EventId)
        .into_tuple::<(i64, i64)>()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// Whether a FIFO position can be reported for `part` at all (D7): `waitlisted`, event
/// `published` and `now < starts_at`.
#[must_use]
pub fn position_applies(part: &event_participations::Model, event: &events::Model) -> bool {
    part.status == RegistrationStatus::Waitlisted.as_str()
        && event.status == EventStatus::Published.as_str()
        && Utc::now() < event.starts_at
}

/// 1-based FIFO positions (`registered_at ASC, id ASC`) of the eligible waitlisted rows
/// (`users.status = 'active'`) of the given events, keyed by participation id.
///
/// # Errors
/// A database error.
pub async fn fifo_positions_for_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::Id)
        .column(event_participations::Column::EventId)
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .order_by_asc(event_participations::Column::EventId)
        .order_by_asc(event_participations::Column::RegisteredAt)
        .order_by_asc(event_participations::Column::Id)
        .into_tuple::<(i64, i64)>()
        .all(db)
        .await?;
    let mut positions = HashMap::with_capacity(rows.len());
    let mut current_event = None;
    let mut next = 0_i64;
    for (id, event_id) in rows {
        if current_event != Some(event_id) {
            current_event = Some(event_id);
            next = 0;
        }
        next += 1;
        positions.insert(id, next);
    }
    Ok(positions)
}

/// [`waitlist_position`] for a caller that already holds the event row.
///
/// # Errors
/// A database error.
pub async fn waitlist_position_for_event<C: ConnectionTrait>(
    db: &C,
    part: &event_participations::Model,
    event: &events::Model,
) -> Result<Option<i64>, AppError> {
    if !position_applies(part, event) {
        return Ok(None);
    }
    let owner_active = users::Entity::find_by_id(part.user_id)
        .one(db)
        .await?
        .is_some_and(|u| u.status == AccountStatus::Active.as_str());
    if !owner_active {
        return Ok(None);
    }
    let ahead = attendee_rows_of_active_users(event.id, RegistrationStatus::Waitlisted)
        .filter(
            Condition::any()
                .add(event_participations::Column::RegisteredAt.lt(part.registered_at))
                .add(
                    Condition::all()
                        .add(event_participations::Column::RegisteredAt.eq(part.registered_at))
                        .add(event_participations::Column::Id.lt(part.id)),
                ),
        )
        .count(db)
        .await?;
    Ok(Some(to_i64(ahead) + 1))
}

/// `waitlist_position` of RegistrationView (D7): 1-based FIFO position among the eligible
/// waitlisted rows, only while the row is `waitlisted`, the event is `published`,
/// `now < starts_at` and the owner is `active`; otherwise `None`.
///
/// # Errors
/// A database error.
pub async fn waitlist_position<C: ConnectionTrait>(
    db: &C,
    part: &event_participations::Model,
) -> Result<Option<i64>, AppError> {
    if part.status != RegistrationStatus::Waitlisted.as_str() {
        return Ok(None);
    }
    let Some(event) = events::Entity::find_by_id(part.event_id).one(db).await? else {
        return Ok(None);
    };
    waitlist_position_for_event(db, part, &event).await
}

/// `published` and `now < coalesce(registration_closes_at, starts_at)`.
fn registration_window_open(event: &events::Model) -> bool {
    event.status == EventStatus::Published.as_str()
        && Utc::now() < event.registration_closes_at.unwrap_or(event.starts_at)
}

/// `registration_window.waitlist_available` (D9): `published` and the registration window is open
/// and (`registered_count >= capacity` or an eligible waitlisted row exists).
///
/// # Errors
/// A database error.
pub async fn waitlist_available<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
) -> Result<bool, AppError> {
    if !registration_window_open(event) {
        return Ok(false);
    }
    if event.registered_count >= event.capacity {
        return Ok(true);
    }
    Ok(eligible_waitlist_count(db, event.id).await? > 0)
}

/// [`waitlist_available`] for several events with one query, keyed by event id (list views).
///
/// # Errors
/// A database error.
pub async fn waitlist_available_for_events<C: ConnectionTrait>(
    db: &C,
    events: &[&events::Model],
) -> Result<HashMap<i64, bool>, AppError> {
    let mut available: HashMap<i64, bool> = HashMap::with_capacity(events.len());
    let mut to_check = Vec::new();
    for event in events {
        if !registration_window_open(event) {
            available.insert(event.id, false);
        } else if event.registered_count >= event.capacity {
            available.insert(event.id, true);
        } else {
            to_check.push(event.id);
        }
    }
    if !to_check.is_empty() {
        let rows: Vec<i64> = event_participations::Entity::find()
            .select_only()
            .column(event_participations::Column::EventId)
            .distinct()
            .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
            .filter(event_participations::Column::EventId.is_in(to_check.iter().copied()))
            .filter(
                event_participations::Column::ParticipationType
                    .eq(ParticipationType::Attendee.as_str()),
            )
            .filter(
                event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()),
            )
            .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
            .into_tuple::<i64>()
            .all(db)
            .await?;
        for id in to_check {
            available.insert(id, rows.contains(&id));
        }
    }
    Ok(available)
}

/// Number of attendee `waitlisted` rows per event (Admin-only `waitlisted_count`, design 8.5.1);
/// events without any are absent from the map.
///
/// # Errors
/// A database error.
pub async fn waitlisted_counts_for_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::EventId)
        .column_as(event_participations::Column::Id.count(), "cnt")
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()))
        .group_by(event_participations::Column::EventId)
        .into_tuple::<(i64, i64)>()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

// ---------------------------------------------------------------------------------------------
// FIFO selection & promotion primitives
// ---------------------------------------------------------------------------------------------

/// Select and lock (`FOR UPDATE OF ep` only: `users` is joined, never locked) up to `limit`
/// eligible waitlisted rows of the event in FIFO order (design 6.11.10 step 6b).
async fn select_and_lock_fifo_candidates(
    tx: &DatabaseTransaction,
    event_id: i64,
    limit: i64,
) -> Result<Vec<event_participations::Model>, AppError> {
    if limit <= 0 {
        return Ok(Vec::new());
    }
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT ep.id
  FROM event_participations ep
  JOIN users u ON u.id = ep.user_id AND u.status = 'active'
 WHERE ep.event_id = $1 AND ep.participation_type = 'attendee' AND ep.status = 'waitlisted'
 ORDER BY ep.registered_at ASC, ep.id ASC
 LIMIT $2
 FOR UPDATE OF ep",
            [event_id.into(), limit.into()],
        ))
        .await?;
    let ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(ids))
        .order_by_asc(event_participations::Column::RegisteredAt)
        .order_by_asc(event_participations::Column::Id)
        .all(tx)
        .await?)
}

/// Lock the attendee applications of `participation_ids` in ascending id order and key them by
/// `participation_id`.
async fn lock_applications(
    tx: &DatabaseTransaction,
    participation_ids: &[i64],
) -> Result<HashMap<i64, AttendeeAppModel>, AppError> {
    if participation_ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(attendee_applications::Entity::find()
        .filter(
            attendee_applications::Column::ParticipationId.is_in(participation_ids.iter().copied()),
        )
        .order_by_asc(attendee_applications::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?
        .into_iter()
        .map(|a| (a.participation_id, a))
        .collect())
}

/// One promoted waiting-list entry.
struct Promotion {
    participation: event_participations::Model,
    application: AttendeeAppModel,
    outbox_id: Option<i64>,
}

/// `waitlisted -> pending` (guarded) plus the promotion audit trail and the `waitlist.promoted`
/// outbox row. Callers hold the participation and application locks.
async fn apply_promotion(
    tx: &DatabaseTransaction,
    part: &event_participations::Model,
    app: AttendeeAppModel,
    promoted_by: Option<i64>,
    override_reason: Option<String>,
    mode: &str,
) -> Result<Promotion, AppError> {
    let now = Utc::now().fixed_offset();
    let participation = guarded_transition_attendee(
        tx,
        part.id,
        RegistrationStatus::Waitlisted,
        RegistrationStatus::Pending,
        None,
        now,
    )
    .await?;
    let mut am = app.into_active_model();
    am.promoted_at = Set(Some(now));
    am.promoted_by = Set(promoted_by);
    am.promotion_override_reason = Set(override_reason);
    am.updated_at = Set(now);
    let application = am.update(tx).await?;
    let outbox_id = outbox::insert_waitlist_promoted(tx, application.id, mode).await?;
    Ok(Promotion {
        participation,
        application,
        outbox_id,
    })
}

/// Auto-FIFO promotion (D1, ADR-032), run inside the caller's transaction after T3, T4, T5 and a
/// successful API-32 update of a `published` event. The caller holds `events FOR UPDATE`.
///
/// Runs only while `event.status = 'published' AND now < starts_at`; promotes at most
/// `slots = max(0, capacity - registered_count - active_pending_count)` eligible waitlisted rows
/// in `(registered_at, id)` order. Suspended users are skipped and keep their FIFO place.
/// Returns the ids of the `waitlist.promoted` outbox rows to enqueue after commit.
///
/// # Errors
/// A database error (including `55P03` lock timeouts).
pub async fn promote_eligible_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
) -> Result<Vec<i64>, AppError> {
    if event.status != EventStatus::Published.as_str() || Utc::now() >= event.starts_at {
        return Ok(Vec::new());
    }
    let pending = active_pending_count(tx, event.id).await?;
    let slots = (i64::from(event.capacity) - i64::from(event.registered_count) - pending).max(0);
    if slots == 0 {
        return Ok(Vec::new());
    }
    let candidates = select_and_lock_fifo_candidates(tx, event.id, slots).await?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let part_ids: Vec<i64> = candidates.iter().map(|c| c.id).collect();
    let mut apps = lock_applications(tx, &part_ids).await?;
    // No `users FOR SHARE` here: auto mode writes `promoted_by = NULL` (nothing to protect with an
    // FK), the active filter is the plain join above, and a second user-lock batch would invert the
    // lock order against `admin_users` role/suspend transactions (the caller may already hold user
    // locks).
    //
    // The acting admin's own waitlisted row may be promoted here on purpose: auto-promotion is
    // FIFO-fair, and approving that row still needs another admin (self-action guard on API-50).

    let mut outbox_ids = Vec::new();
    for part in &candidates {
        let app = apps.remove(&part.id).ok_or_else(|| {
            AppError::Internal(format!(
                "waitlisted participation {} missing attendee_applications row",
                part.id
            ))
        })?;
        let promoted = apply_promotion(tx, part, app, None, None, MODE_AUTO_FIFO).await?;
        outbox_ids.extend(promoted.outbox_id);
    }
    tracing::info!(
        event_pid = %event.pid,
        promoted = candidates.len(),
        "auto-promoted waiting list entries"
    );
    Ok(outbox_ids)
}

// ---------------------------------------------------------------------------------------------
// API-65: join the waiting list directly
// ---------------------------------------------------------------------------------------------

/// Join the waiting list inside an existing transaction (API-65, design 8.21.1, D3). Returns the
/// new participation, its application, the event and the `waitlist.joined` outbox id.
///
/// Check order: draft 404, cancelled/completed 409, window closed 409, per-user conflicts,
/// `application_limit_reached`, then the Bypass Guard (`event_not_full`).
///
/// # Errors
/// See the order above; `account_suspended`, `validation_failed`, database errors.
pub async fn join_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    settings: &RegistrationSettings,
    event_pid: &str,
    reason: &str,
) -> Result<
    (
        event_participations::Model,
        AttendeeAppModel,
        events::Model,
        Option<i64>,
    ),
    AppError,
> {
    if !policies::can_join_waitlist(actor.status) {
        return Err(AppError::AccountSuspended);
    }
    let cleaned_reason = normalize_reason(reason, settings)?;
    let pid = parse_pid(event_pid)?;

    let event = events::Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: not_open_reason(event_status),
            });
        }
        EventStatus::Published => {}
    }
    // No grandfathering for a direct join: the window must be open.
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(event_status),
        });
    }

    let participations =
        event_participations::Model::find_all_for_update(tx, event.id, actor.id).await?;
    let attendee_attempts = participation::check_attendee_conflicts(tx, &participations).await?;
    if attendee_attempts >= settings.max_applications_per_event {
        return Err(AppError::ApplicationLimitReached {
            limit: settings.max_applications_per_event,
        });
    }

    // Bypass Guard (D3): only a full event or a non-empty eligible waiting list accepts joins.
    if event.registered_count < event.capacity && eligible_waitlist_count(tx, event.id).await? == 0
    {
        return Err(AppError::EventNotFull);
    }

    let now = Utc::now().fixed_offset();
    let participation_row = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(actor.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        status: Set(RegistrationStatus::Waitlisted.as_str().to_string()),
        registered_at: Set(now),
        cancelled_at: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;

    let application = attendee_applications::ActiveModel {
        pid: Set(Uuid::new_v4()),
        participation_id: Set(participation_row.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        reason: Set(cleaned_reason),
        submitted_at: Set(now),
        source_type: Set(SOURCE_TYPE_DIRECT.to_string()),
        source_speaker_submission_id: Set(None),
        waitlisted_at: Set(Some(now)),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        review_note: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;

    let outbox_id = outbox::insert_waitlist_joined(tx, application.id, SOURCE_TYPE_DIRECT).await?;
    Ok((participation_row, application, event, outbox_id))
}

/// Join the waiting list (`POST /api/v1/events/{event_id}/waitlist`, API-65).
///
/// # Errors
/// See [`join_in_tx`].
pub async fn join(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    if !policies::can_join_waitlist(actor.status) {
        return Err(AppError::AccountSuspended);
    }
    let settings = AppSettings::get(ctx)?;
    let cleaned_reason = normalize_reason(reason, &settings.registration)?;
    let _ = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (participation_row, application, event, outbox_id) = join_in_tx(
        &tx,
        actor,
        &settings.registration,
        event_pid,
        &cleaned_reason,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %participation_row.pid,
        application_pid = %application.pid,
        actor_pid = %actor.pid,
        reason_len = application.reason.chars().count(),
        "joined waiting list"
    );
    Ok((participation_row, application, event))
}

// ---------------------------------------------------------------------------------------------
// API-66: admin list
// ---------------------------------------------------------------------------------------------

/// Parsed query of `GET /api/v1/admin/waitlist` (API-66).
#[derive(Debug, Default)]
pub struct WaitlistFilter {
    pub event_id: Option<Uuid>,
    /// `direct` or `speaker_fallback`.
    pub source_type: Option<String>,
    /// `active` or `suspended` (default: both).
    pub applicant_status: Option<AccountStatus>,
    pub q: Option<String>,
    /// `-waitlisted_at` (newest first); default FIFO.
    pub descending: bool,
}

impl WaitlistFilter {
    /// Parse and validate the API-66 query parameters.
    ///
    /// # Errors
    /// `validation_failed` on `event_id`, `source_type`, `applicant_status`, `q` (longer than
    /// 100 characters after trimming) or `sort`.
    pub fn parse(
        event_id: Option<&str>,
        source_type: Option<&str>,
        applicant_status: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = participation::parse_optional_event_id(event_id)?;
        let source_type = match source_type {
            None => None,
            Some(v @ (SOURCE_TYPE_DIRECT | SOURCE_TYPE_SPEAKER_FALLBACK)) => Some(v.to_string()),
            Some(_) => {
                return Err(AppError::validation(
                    "source_type",
                    "invalid_source_type",
                    "Giá trị source_type không hợp lệ.",
                ))
            }
        };
        let applicant_status = match applicant_status {
            None => None,
            Some("active") => Some(AccountStatus::Active),
            Some("suspended") => Some(AccountStatus::Suspended),
            Some(_) => {
                return Err(AppError::validation(
                    "applicant_status",
                    "invalid_applicant_status",
                    "Giá trị applicant_status không hợp lệ.",
                ))
            }
        };
        let q = match q.map(str::trim).filter(|t| !t.is_empty()) {
            None => None,
            Some(text) if text.chars().count() > SEARCH_MAX_LENGTH => {
                return Err(AppError::validation_with_params(
                    "q",
                    "length",
                    "q tối đa 100 ký tự.",
                    json!({ "max": SEARCH_MAX_LENGTH }),
                ))
            }
            Some(text) => Some(text.to_string()),
        };
        let descending = match sort {
            None | Some("waitlisted_at") => false,
            Some("-waitlisted_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            event_id,
            source_type,
            applicant_status,
            q,
            descending,
        })
    }
}

/// One item of `GET /api/v1/admin/waitlist` (API-66, design 8.21.2).
#[derive(Debug, Clone)]
pub struct WaitlistRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub event: events::Model,
    pub applicant: users::Model,
    /// `pid` of the source speaker submission of a fallback entry.
    pub source_submission_pid: Option<Uuid>,
    pub seats_remaining: i32,
    pub active_pending_count: i64,
    pub effective_status: &'static str,
    /// 1-based FIFO position among eligible rows; `None` for suspended users or when
    /// `effective_status != "waitlisted"`.
    pub fifo_position: Option<i64>,
    pub is_eligible_for_auto_promote: bool,
    pub can_promote_fifo: bool,
    pub can_promote_with_override: bool,
}

/// List the waiting list for Admins (`GET /api/v1/admin/waitlist`, API-66).
///
/// # Errors
/// `forbidden` for non-admins or suspended admins, database errors.
pub async fn admin_list(
    ctx: &AppContext,
    actor: &Actor,
    filter: WaitlistFilter,
    page: &PageParams,
) -> Result<PageResponse<WaitlistRow>, AppError> {
    if !policies::can_manage_waitlist(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }

    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .join(
            JoinType::InnerJoin,
            ParticipationRelation::AttendeeApplications.def(),
        )
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()));
    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }
    if let Some(source_type) = filter.source_type.as_deref() {
        select = select.filter(attendee_applications::Column::SourceType.eq(source_type));
    }
    if let Some(status) = filter.applicant_status {
        select = select.filter(users::Column::Status.eq(status.as_str()));
    }
    if let Some(q) = filter.q.as_deref() {
        // Bind parameter only; `\`, `%` and `_` in `q` are literal thanks to `ESCAPE chr(92)`.
        let pattern = ilike_pattern(q);
        let like = |column: &str| {
            Expr::cust_with_values(
                format!(r#"{column} ILIKE $1 ESCAPE chr(92)"#),
                [pattern.clone()],
            )
        };
        select = select.filter(
            Condition::any()
                .add(like(r#""users"."name""#))
                .add(like(r#""users"."email""#))
                .add(like(r#""events"."title""#)),
        );
    }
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
    if fetched.page.is_empty() {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: fetched.meta,
        });
    }

    let mut event_ids: Vec<i64> = fetched.page.iter().map(|p| p.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let events_by_id: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids.iter().copied()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    let user_ids: Vec<i64> = fetched.page.iter().map(|p| p.user_id).collect();
    let users_by_id: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let part_ids: Vec<i64> = fetched.page.iter().map(|p| p.id).collect();
    let apps = AttendeeAppModel::find_map_by_participation_ids(&ctx.db, &part_ids).await?;
    let source_pids = participation::source_submission_pids(&ctx.db, apps.values()).await?;
    let positions = fifo_positions_for_events(&ctx.db, &event_ids).await?;
    let pending_counts = active_pending_counts_for_events(&ctx.db, &event_ids).await?;
    let now = Utc::now();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let event = events_by_id
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        let applicant = users_by_id
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
        let application = apps.get(&part.id).cloned();
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let event_status = event.status_enum()?;
        let effective_status = effective_attendee_status(
            RegistrationStatus::Waitlisted,
            event_status,
            event.starts_at,
            now,
        );
        let applicant_active = applicant.status == AccountStatus::Active.as_str();
        let fifo_position = if applicant_active && effective_status == "waitlisted" {
            positions.get(&part.id).copied()
        } else {
            None
        };
        let promotable = actor.id != applicant.id
            && applicant_active
            && event_status == EventStatus::Published
            && now < event.starts_at;
        rows.push(WaitlistRow {
            seats_remaining: (event.capacity - event.registered_count).max(0),
            active_pending_count: pending_counts.get(&event.id).copied().unwrap_or(0),
            effective_status,
            is_eligible_for_auto_promote: fifo_position.is_some(),
            can_promote_fifo: promotable && fifo_position == Some(1),
            can_promote_with_override: promotable,
            fifo_position,
            participation: part,
            application,
            event,
            applicant,
            source_submission_pid,
        });
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

// ---------------------------------------------------------------------------------------------
// API-67: promote one entry
// ---------------------------------------------------------------------------------------------

fn normalize_override_reason(raw: &str, settings: &WaitlistSettings) -> Result<String, AppError> {
    let cleaned = crate::extractors::valid_json::clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            "override_reason",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    let len = cleaned.chars().count();
    let params = json!({ "min": 1, "max": settings.override_reason_max_length });
    if len == 0 {
        return Err(AppError::validation_with_params(
            "override_reason",
            "required",
            &format!(
                "Vui lòng nhập lý do bỏ qua thứ tự FIFO (1 đến {} ký tự).",
                settings.override_reason_max_length
            ),
            params,
        ));
    }
    if len > settings.override_reason_max_length {
        return Err(AppError::validation_with_params(
            "override_reason",
            "length",
            &format!(
                "Lý do bỏ qua thứ tự FIFO phải từ 1 đến {} ký tự.",
                settings.override_reason_max_length
            ),
            params,
        ));
    }
    Ok(cleaned)
}

/// `errors.reason` for an event that no longer accepts waiting-list actions.
fn not_open_for_waitlist_action(event: &events::Model) -> Result<(), AppError> {
    match event.status_enum()? {
        EventStatus::Draft => Err(AppError::NotFound),
        EventStatus::Cancelled => Err(AppError::EventNotOpenForRegistration {
            reason: "cancelled",
        }),
        EventStatus::Completed => Err(AppError::EventNotOpenForRegistration {
            reason: "completed",
        }),
        EventStatus::Published => {
            if event.starts_at <= Utc::now() {
                Err(AppError::EventNotOpenForRegistration { reason: "started" })
            } else {
                Ok(())
            }
        }
    }
}

/// Promote one waitlisted entry to `pending` (`POST /api/v1/admin/waitlist/{id}/promote`,
/// API-67, design 8.21.3). A promoted entry is awaiting review, not a seat (D17).
///
/// Check order (after the self-action guard): idempotent 200 when already `pending` with
/// `promoted_at`; `registration_not_waitlisted`; event published and `now < starts_at`;
/// `applicant_not_active`; FIFO head (unless `override_fifo`).
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`override_reason`), `registration_not_waitlisted`,
/// `event_not_open_for_registration`, `applicant_not_active`, `waitlist_fifo_violation`.
pub async fn promote(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    override_fifo: bool,
    override_reason: Option<&str>,
) -> Result<AdminApplicationRow, AppError> {
    if !policies::can_manage_waitlist(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let reason = if override_fifo {
        Some(normalize_override_reason(
            override_reason.unwrap_or_default(),
            &settings.waitlist,
        )?)
    } else {
        None
    };
    let pid = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let outbox_id = promote_in_tx(&tx, admin, pid, override_fifo, reason).await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        registration_pid = %pid,
        admin_pid = %admin.pid,
        override_fifo,
        promoted = outbox_id.is_some(),
        "waiting list entry promoted"
    );
    participation::admin_get_application(ctx, admin, registration_pid).await
}

async fn promote_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    registration_pid: Uuid,
    override_fifo: bool,
    override_reason: Option<String>,
) -> Result<Option<i64>, AppError> {
    // events -> participation -> application -> users (self-action guard inside).
    let ctx = lock_application_for_review(tx, admin, registration_pid).await?;
    let fresh_admin = Actor {
        id: ctx.admin_row.id,
        pid: ctx.admin_row.pid,
        role: ctx.admin_row.role()?,
        status: ctx.admin_row.account_status()?,
    };
    if !policies::can_promote_waitlist_entry(&fresh_admin, ctx.part.user_id) {
        return Err(AppError::Forbidden);
    }

    // Idempotent 200: already promoted (never overwrite the audit trail or re-notify).
    if ctx.part.status == RegistrationStatus::Pending.as_str()
        && ctx
            .application
            .as_ref()
            .is_some_and(|a| a.promoted_at.is_some())
    {
        return Ok(None);
    }
    if ctx.part.status != RegistrationStatus::Waitlisted.as_str() {
        return Err(AppError::RegistrationNotWaitlisted {
            status: Some(ctx.part.status),
        });
    }
    not_open_for_waitlist_action(&ctx.event)?;
    if ctx.applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    if !override_fifo {
        let head = attendee_rows_of_active_users(ctx.event.id, RegistrationStatus::Waitlisted)
            .filter(
                Condition::any()
                    .add(event_participations::Column::RegisteredAt.lt(ctx.part.registered_at))
                    .add(
                        Condition::all()
                            .add(
                                event_participations::Column::RegisteredAt
                                    .eq(ctx.part.registered_at),
                            )
                            .add(event_participations::Column::Id.lt(ctx.part.id)),
                    ),
            )
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
            .one(tx)
            .await?;
        if let Some(head) = head {
            return Err(AppError::WaitlistFifoViolation {
                head_registration_id: Some(head.pid),
            });
        }
    }

    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "waitlisted participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;
    let mode = if override_fifo {
        MODE_ADMIN_OVERRIDE
    } else {
        MODE_ADMIN_FIFO
    };
    let promoted = apply_promotion(
        tx,
        &ctx.part,
        app,
        Some(ctx.admin_row.id),
        if override_fifo { override_reason } else { None },
        mode,
    )
    .await?;
    Ok(promoted.outbox_id)
}

// ---------------------------------------------------------------------------------------------
// API-68: promote the next N entries
// ---------------------------------------------------------------------------------------------

/// One entry promoted by API-68.
#[derive(Debug, Clone)]
pub struct PromotedEntry {
    pub registration_pid: Uuid,
    pub user_pid: Uuid,
    pub promoted_at: DateTime<FixedOffset>,
}

/// Result of API-68 (design 8.21.4).
#[derive(Debug, Clone)]
pub struct PromoteNextOutcome {
    pub event: events::Model,
    pub requested_count: i64,
    pub promoted: Vec<PromotedEntry>,
    pub remaining_eligible_waitlist_count: i64,
}

/// Promote the next `count` eligible waitlisted entries in FIFO order
/// (`POST /api/v1/admin/events/{event_id}/waitlist/promote-next`, API-68, design 8.21.4).
/// Not limited by free seats: a pending row is not a seat and API-50 rechecks capacity (D10).
///
/// `count` defaults to 1 and must be within `1..=settings.waitlist.max_batch_promote`. The whole
/// request is refused with `403 forbidden` when the admin's own entry is among the selected
/// candidates, so FIFO is never silently skipped.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`count`), `event_not_open_for_registration`.
pub async fn promote_next(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: &str,
    count: Option<i64>,
) -> Result<PromoteNextOutcome, AppError> {
    if !policies::can_manage_waitlist(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let max = i64::try_from(settings.waitlist.max_batch_promote).unwrap_or(i64::MAX);
    let requested = count.unwrap_or(1);
    if !(1..=max).contains(&requested) {
        return Err(AppError::validation_with_params(
            "count",
            "range",
            &format!("count phải từ 1 đến {max}."),
            json!({ "min": 1, "max": max }),
        ));
    }
    let pid = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    not_open_for_waitlist_action(&event)?;

    let candidates = select_and_lock_fifo_candidates(&tx, event.id, requested).await?;
    if candidates.iter().any(|c| c.user_id == admin.id) {
        return Err(AppError::Forbidden);
    }
    let part_ids: Vec<i64> = candidates.iter().map(|c| c.id).collect();
    let mut apps = lock_applications(&tx, &part_ids).await?;
    let mut user_ids: Vec<i64> = candidates.iter().map(|c| c.user_id).collect();
    user_ids.push(admin.id);
    let user_rows = crate::models::users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == admin.id)
        .ok_or(AppError::Unauthorized)?;
    if admin_row.role()? != Role::Admin || admin_row.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let user_pids: HashMap<i64, Uuid> = user_rows.iter().map(|u| (u.id, u.pid)).collect();

    let mut promoted = Vec::with_capacity(candidates.len());
    let mut outbox_ids = Vec::new();
    for part in &candidates {
        let app = apps.remove(&part.id).ok_or_else(|| {
            AppError::Internal(format!(
                "waitlisted participation {} missing attendee_applications row",
                part.id
            ))
        })?;
        let done = apply_promotion(&tx, part, app, Some(admin.id), None, MODE_ADMIN_FIFO).await?;
        outbox_ids.extend(done.outbox_id);
        promoted.push(PromotedEntry {
            registration_pid: done.participation.pid,
            user_pid: user_pids.get(&part.user_id).copied().unwrap_or_default(),
            promoted_at: done
                .application
                .promoted_at
                .unwrap_or_else(|| Utc::now().fixed_offset()),
        });
    }
    let remaining = eligible_waitlist_count(&tx, event.id).await?;
    tx.commit().await?;
    for id in outbox_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        event_pid = %event.pid,
        admin_pid = %admin.pid,
        requested = requested,
        promoted = promoted.len(),
        "waiting list batch promoted"
    );
    Ok(PromoteNextOutcome {
        event,
        requested_count: requested,
        promoted,
        remaining_eligible_waitlist_count: remaining,
    })
}

// ---------------------------------------------------------------------------------------------
// API-69: reject a waitlisted entry
// ---------------------------------------------------------------------------------------------

/// Reject a waitlisted entry (`POST /api/v1/admin/waitlist/{id}/reject`, API-69, design 8.21.5).
/// Idempotent `200` when already `rejected`; allowed after `starts_at` while the event is
/// `published`; never promotes and never touches `registered_count`.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`review_note`), `registration_not_waitlisted`,
/// `event_not_open_for_registration`.
pub async fn reject(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: &str,
) -> Result<AdminApplicationRow, AppError> {
    if !policies::can_manage_waitlist(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let note = normalize_required_review_note(review_note, &settings.registration)?;
    let pid = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let outbox_id = reject_in_tx(&tx, admin, pid, note).await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        registration_pid = %pid,
        admin_pid = %admin.pid,
        rejected = outbox_id.is_some(),
        "waiting list entry rejected"
    );
    participation::admin_get_application(ctx, admin, registration_pid).await
}

async fn reject_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    registration_pid: Uuid,
    note: String,
) -> Result<Option<i64>, AppError> {
    let ctx = lock_application_for_review(tx, admin, registration_pid).await?;
    let fresh_admin = Actor {
        id: ctx.admin_row.id,
        pid: ctx.admin_row.pid,
        role: ctx.admin_row.role()?,
        status: ctx.admin_row.account_status()?,
    };
    if !policies::can_reject_waitlist_entry(&fresh_admin, ctx.part.user_id) {
        return Err(AppError::Forbidden);
    }

    if ctx.part.status == RegistrationStatus::Rejected.as_str() {
        return Ok(None);
    }
    if ctx.part.status != RegistrationStatus::Waitlisted.as_str() {
        return Err(AppError::RegistrationNotWaitlisted {
            status: Some(ctx.part.status),
        });
    }
    match ctx.event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "cancelled",
            })
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "completed",
            })
        }
        // Published events stay rejectable after `starts_at` so Admins can close the entry out.
        EventStatus::Published => {}
    }
    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "waitlisted participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;

    let now = Utc::now().fixed_offset();
    guarded_transition_attendee(
        tx,
        ctx.part.id,
        RegistrationStatus::Waitlisted,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await?;
    let mut am = app.into_active_model();
    am.reviewed_by = Set(Some(ctx.admin_row.id));
    am.reviewed_at = Set(Some(now));
    am.review_note = Set(Some(note));
    am.updated_at = Set(now);
    let updated = am.update(tx).await?;
    Ok(
        outbox::insert_attendee_application_reviewed(tx, updated.id, ApplicationDecision::Rejected)
            .await?,
    )
}
